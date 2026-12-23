use std::collections::HashSet;
use std::time::Duration;

use chrono::{DateTime, Days, NaiveDate, NaiveDateTime, Utc};
use gus_anim_state::Timeline;
pub use gus_combobox::Nav;
use gus_combobox::{Combobox, Outcome};
use ray_core::{matches_query, DomainError, Due, ProjectId, Store, Tag, TagId, Task, TaskId, ThemeMode, View, WriteOp, PROJECT_COLORS};
use semver::Version;

use crate::keys::KeyAction;
use crate::present::{self, CalDay, Tone};
use crate::update::{self, Release, UpdateError};

const INBOX_COLOR: &str = "#8E8E93";
/// Linhas da lista de sugestões do campo de tag.
const MAX_TAG_OPTIONS: usize = 6;

/// Resultado de uma tecla no campo de tag: `handled` = consumida; `text` = novo conteúdo do campo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagKey {
    pub handled: bool,
    pub text: String,
    /// A tarefa ganhou uma tag (Pick ou Enter com texto).
    pub added: bool,
}

/// O que o usuário digitou, sem espaços nem o `#` do começo.
fn tag_query(query: &str) -> &str {
    query.trim().trim_start_matches('#')
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: TaskId,
    pub title: String,
    pub notes: String,
    pub done: bool,
    pub leaving: bool,
    pub pulse: bool,
    pub fresh: bool,
    pub group_header: String,
    pub group_sub: String,
    pub meta: String,
    pub progress: String,
    pub blocked: bool,
    pub tone: Tone,
    pub project_name: String,
    pub project_color: String,
    pub show_project: bool,
    pub has_project: bool,
    pub date_label: String,
    pub date_tone: Tone,
    pub time_label: String,
    pub time_tone: Tone,
    pub tags: Vec<(TagId, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NavRow {
    pub view: View,
    pub label: String,
    pub color: String,
    pub count: usize,
    pub alert: bool,
}

impl NavRow {
    pub fn view_project(&self) -> Option<ProjectId> {
        match self.view {
            View::Project(id) => Some(id),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickDate {
    Today,
    Tomorrow,
    NextWeek,
    Clear,
}

/// Página no lugar da lista de tarefas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Tasks,
    Settings,
}

impl Page {
    pub fn as_int(self) -> i32 {
        match self {
            Page::Tasks => 0,
            Page::Settings => 1,
        }
    }
}

/// Verificação de atualização.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckStatus {
    Idle,
    Checking,
    UpToDate,
    Available,
    /// Só para verificação manual; a automática falha em silêncio.
    Failed,
}

/// Em qual parte da lista uma tarefa cai; o início de cada parte ganha um cabeçalho.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Open,
    Day(NaiveDate),
    Done,
}

/// Saída animada de uma linha. `Deleting` apaga a tarefa do store quando termina.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Exit {
    Lingering,
    Leaving,
    Deleting,
}

/// Concluída: fica visível um instante, depois sai.
const COMPLETE_SCRIPT: [(Exit, Duration); 2] = [(Exit::Lingering, Duration::from_millis(600)), (Exit::Leaving, Duration::from_millis(220))];
const DELETE_SCRIPT: [(Exit, Duration); 1] = [(Exit::Deleting, Duration::from_millis(220))];
/// A hora da tarefa chegou: a linha pulsa uma vez.
const PULSE_SCRIPT: [((), Duration); 1] = [((), Duration::from_millis(700))];

pub struct Controller {
    pub store: Store,
    persist: Box<dyn FnMut(Vec<WriteOp>)>,
    pub view: View,
    pub expanded: Option<TaskId>,
    pub selected: Option<TaskId>,
    pub adding: bool,
    pub filter: String,
    pub filter_open: bool,
    pub show_done: bool,
    /// Tarefa recém-criada (a linha entra crescendo uma única vez).
    pub fresh: Option<TaskId>,
    pub popover_task: Option<TaskId>,
    pub popover_month: NaiveDate,
    exits: Timeline<TaskId, Exit>,
    pulses: Timeline<TaskId, ()>,
    /// Lista de sugestões do campo de tag com foco (só um por vez) e a tarefa desse campo.
    tag_combo: Combobox,
    tag_task: Option<TaskId>,
    /// Tarefas apagadas nesta sessão: o desfazer que as restaura volta a selecioná-las.
    deleted: HashSet<TaskId>,
    pub page: Page,
    /// Overlay de atalhos (F1 / ?).
    pub help_open: bool,
    pub current_version: Version,
    pub check: CheckStatus,
    check_manual: bool,
    release: Option<Release>,
}

impl Controller {
    pub fn new(store: Store, persist: Box<dyn FnMut(Vec<WriteOp>)>) -> Self {
        let popover_month = present::first_of_month(store.today());
        Self {
            store,
            persist,
            view: View::Today,
            expanded: None,
            selected: None,
            adding: false,
            filter: String::new(),
            filter_open: false,
            show_done: false,
            fresh: None,
            popover_task: None,
            popover_month,
            exits: Timeline::new(),
            pulses: Timeline::new(),
            tag_combo: Combobox::default(),
            tag_task: None,
            deleted: HashSet::new(),
            page: Page::Tasks,
            help_open: false,
            current_version: update::current_version(),
            check: CheckStatus::Idle,
            check_manual: false,
            release: None,
        }
    }

    /// Envia as gravações pendentes e solta o foco de tarefas que saíram da visão.
    fn flush(&mut self) {
        let ops = self.store.take_ops();
        if !ops.is_empty() {
            (self.persist)(ops);
        }
        self.drop_stale_focus();
    }

    /// Tarefa aparece na visão atual (o filtro de texto não conta: editar o título não fecha a tarefa).
    fn in_view(&self, id: TaskId) -> bool {
        let Some(task) = self.store.task(id) else { return false };
        if self.exits.phase(&id).is_some() {
            return true;
        }
        let today = self.store.today();
        match self.view {
            _ if task.is_done() => self.show_done && matches!(self.view, View::Project(p) if task.project_id == Some(p)),
            View::Today => task.due.is_some_and(|d| d.date <= today),
            View::Upcoming => task.due.is_some_and(|d| d.date > today),
            View::Inbox => task.project_id.is_none(),
            View::Project(p) => task.project_id == Some(p),
        }
    }

    /// Depois de uma mudança, `expanded`/`selected`/`popover_task` não podem apontar para uma
    /// tarefa invisível (o teclado agiria nela: Delete, Ctrl+Enter, Ctrl+D…).
    fn drop_stale_focus(&mut self) {
        if self.expanded.is_some_and(|id| !self.in_view(id)) {
            self.expanded = None;
        }
        if self.selected.is_some_and(|id| !self.in_view(id)) {
            self.selected = None;
        }
        if self.popover_task.is_some_and(|id| !self.in_view(id)) {
            self.popover_task = None;
        }
    }

    // ---------- leitura ----------

    pub fn nav_rows(&self) -> Vec<NavRow> {
        let counts = self.store.counts();
        let mut rows = vec![
            NavRow { view: View::Today, label: "Hoje".into(), color: String::new(), count: counts.today, alert: counts.overdue },
            NavRow { view: View::Upcoming, label: "Próximos".into(), color: String::new(), count: counts.upcoming, alert: false },
            NavRow { view: View::Inbox, label: "Entrada".into(), color: String::new(), count: counts.inbox, alert: false },
        ];
        rows.extend(self.store.projects().iter().map(|p| NavRow {
            view: View::Project(p.id),
            label: p.name.clone(),
            color: p.color.clone(),
            count: counts.per_project.get(&p.id).copied().unwrap_or(0),
            alert: false,
        }));
        rows
    }

    pub fn selected_nav(&self) -> usize {
        self.nav_rows().iter().position(|r| r.view == self.view).unwrap_or(0)
    }

    pub fn title(&self) -> String {
        match self.view {
            View::Today => "Hoje".into(),
            View::Upcoming => "Próximos".into(),
            View::Inbox => "Entrada".into(),
            View::Project(id) => self.store.project(id).map(|p| p.name.clone()).unwrap_or_default(),
        }
    }

    pub fn subtitle(&self) -> String {
        match self.view {
            View::Today => present::header_date(self.store.today()),
            View::Upcoming => "Próximos dias".into(),
            View::Inbox => "Capture agora, organize depois".into(),
            View::Project(id) => match self.store.counts().per_project.get(&id).copied().unwrap_or(0) {
                1 => "1 pendente".into(),
                n => format!("{n} pendentes"),
            },
        }
    }

    fn keep(&self) -> HashSet<TaskId> {
        self.exits.keys().copied().collect()
    }

    fn is_leaving(&self, id: TaskId) -> bool {
        matches!(self.exits.phase(&id), Some(Exit::Leaving | Exit::Deleting))
    }

    /// Tarefas visíveis, na ordem da lista: as da visão (com o filtro de texto) e, num projeto com
    /// "mostrar concluídas", as concluídas que já saíram.
    fn visible(&self, keep: &HashSet<TaskId>) -> Vec<&Task> {
        let mut out: Vec<&Task> = self.store.view(self.view, keep).into_iter().filter(|t| matches_query(t, &self.filter)).collect();
        if let (View::Project(id), true) = (self.view, self.show_done) {
            let done = self.store.completed_in_project(id).into_iter();
            out.extend(done.filter(|t| !keep.contains(&t.id) && matches_query(t, &self.filter)));
        }
        out
    }

    pub fn rows(&self) -> Vec<Row> {
        let now = self.store.now();
        let today = now.date();
        let keep = self.keep();
        // Concluída fora do `keep` = já saiu; a recém-concluída (lingering) fica na parte aberta.
        let section = |task: &Task| match self.view {
            _ if task.is_done() && !keep.contains(&task.id) => Section::Done,
            View::Upcoming => Section::Day(task.due.expect("Próximos sempre tem data").date),
            _ => Section::Open,
        };
        gus_list::group_runs(self.visible(&keep), section)
            .map(|(start, task)| {
                let group = match start {
                    Some(Section::Day(date)) => present::group_header(date, today),
                    Some(Section::Done) => ("Concluídas".to_string(), String::new()),
                    _ => Default::default(),
                };
                self.row(task, group, now)
            })
            .collect()
    }

    fn row(&self, task: &Task, group: (String, String), now: NaiveDateTime) -> Row {
        let project = task.project_id.and_then(|id| self.store.project(id));
        let (mut meta, tone) = present::meta(task.due, now, self.view);
        if let Some(owner) = &task.claimed_by {
            if !meta.is_empty() {
                meta.push_str(" · ");
            }
            let status = if task.blocked_reason.is_some() { "Bloqueada" } else { "Em andamento" };
            meta.push_str(&format!("{status} · {}", present::agent_name(owner)));
        }
        let (time_label, time_tone) = present::time_label(task.due, now);
        let (date_label, date_tone) = match task.due {
            Some(d) => (present::date_label(d.date, now.date()), if d.date < now.date() { Tone::Late } else { Tone::Normal }),
            None => ("Sem data".to_string(), Tone::Normal),
        };
        Row {
            id: task.id,
            title: task.title.clone(),
            notes: task.notes.clone(),
            done: task.is_done(),
            leaving: self.is_leaving(task.id),
            pulse: self.pulses.phase(&task.id).is_some(),
            fresh: self.fresh == Some(task.id),
            group_header: group.0,
            group_sub: group.1,
            meta,
            blocked: task.blocked_reason.is_some(),
            progress: present::progress(task),
            tone,
            project_name: project.map(|p| p.name.clone()).unwrap_or_else(|| "Entrada".into()),
            project_color: project.map(|p| p.color.clone()).unwrap_or_else(|| INBOX_COLOR.into()),
            show_project: matches!(self.view, View::Today | View::Upcoming),
            has_project: project.is_some(),
            date_label,
            date_tone,
            time_label,
            time_tone,
            tags: task.tags.iter().filter_map(|id| self.store.tag(*id)).map(|t| (t.id, t.name.clone())).collect(),
        }
    }

    pub fn empty_text(&self) -> String {
        if self.adding || !self.rows().is_empty() {
            String::new()
        } else if !self.filter.trim().is_empty() {
            format!("Nada encontrado para “{}”.", self.filter.trim())
        } else {
            "Nada por aqui. Ctrl+N para capturar uma tarefa.".into()
        }
    }

    pub fn done_toggle_label(&self) -> String {
        let View::Project(id) = self.view else { return String::new() };
        match (self.store.completed_in_project(id).len(), self.show_done) {
            (0, _) => String::new(),
            (n, true) => format!("Ocultar concluídas ({n})"),
            (n, false) => format!("Mostrar concluídas ({n})"),
        }
    }

    /// Destinos de "mover para": Entrada + projetos. (id, nome, cor)
    pub fn move_targets(&self) -> Vec<(Option<ProjectId>, String, String)> {
        let mut targets = vec![(None, "Entrada".to_string(), INBOX_COLOR.to_string())];
        targets.extend(self.store.projects().iter().map(|p| (Some(p.id), p.name.clone(), p.color.clone())));
        targets
    }

    pub fn focused_task(&self) -> Option<TaskId> {
        self.expanded.or(self.selected)
    }

    pub fn project_task_count(&self, id: ProjectId) -> usize {
        self.store.task_count_in_project(id)
    }

    pub fn move_needs_confirm(&self, id: TaskId, to: Option<ProjectId>) -> bool {
        self.store.task(id).is_some_and(|t| t.project_id != to && !t.tags.is_empty())
    }

    /// Tags do projeto que a tarefa ainda não tem, na ordem da lista: as que começam com o texto,
    /// depois as que o contêm.
    pub fn tag_options(&self, id: TaskId, query: &str) -> Vec<String> {
        let Some(task) = self.store.task(id) else { return Vec::new() };
        let Some(project_id) = task.project_id else { return Vec::new() };
        let free: Vec<&Tag> = self.store.project_tags(project_id).into_iter().filter(|t| !task.tags.contains(&t.id)).collect();
        gus_combobox::matches(free.iter().copied(), tag_query(query), |t| t.name.as_str())
            .into_iter()
            .take(MAX_TAG_OPTIONS)
            .map(|t| t.name.clone())
            .collect()
    }

    /// Sugestão em cinza (Tab completa): a primeira tag que começa com o texto.
    pub fn tag_suggestion(&self, id: TaskId, prefix: &str) -> String {
        let options = self.tag_options(id, prefix);
        Self::tag_completion(&options, prefix).map(|i| options[i].clone()).unwrap_or_default()
    }

    fn tag_completion(options: &[String], query: &str) -> Option<usize> {
        let refs: Vec<&String> = options.iter().collect();
        gus_combobox::completion(&refs, tag_query(query), |s| s.as_str())
    }

    /// Foco entrou ou saiu do campo de tag da tarefa `id`. Uma saída atrasada de outro campo não
    /// fecha a lista do campo atual.
    pub fn tag_focus(&mut self, id: TaskId, focused: bool) {
        if focused {
            self.tag_combo.open();
            self.tag_task = Some(id);
        } else if self.tag_task == Some(id) {
            self.close_tag_list();
        }
    }

    /// O campo some sem perder o foco quando a tarefa fecha ou a visão muda (o Slint não avisa):
    /// sem a tarefa aberta, a lista dela fecha.
    pub fn drop_stale_tag_list(&mut self) {
        if self.tag_task.is_some() && self.tag_task != self.expanded {
            self.close_tag_list();
        }
    }

    fn close_tag_list(&mut self) {
        self.tag_combo.close();
        self.tag_task = None;
    }

    pub fn tag_input(&mut self) {
        self.tag_combo.input();
    }

    pub fn tag_highlighted(&self) -> Option<usize> {
        self.tag_combo.highlighted()
    }

    pub fn tag_list_open(&self) -> bool {
        self.tag_task.is_some() && self.tag_combo.is_open()
    }

    /// Uma tecla no campo de tag com o texto `query`. Enter sem item destacado usa o texto (como
    /// sempre foi); ↓ / ↑ escolhem na lista; Tab completa; Esc fecha a lista antes de fechar a tarefa.
    pub fn tag_key(&mut self, id: TaskId, query: &str, nav: Nav) -> Result<TagKey, DomainError> {
        let options = self.tag_options(id, query);
        let completion = Self::tag_completion(&options, query);
        let keep = |handled| TagKey { handled, text: query.to_string(), added: false };
        let cleared = |added| TagKey { handled: true, text: String::new(), added };
        Ok(match self.tag_combo.key(nav, options.len(), completion) {
            Outcome::Ignored => keep(false),
            Outcome::Moved | Outcome::Closed => keep(true),
            Outcome::Complete(i) => TagKey { handled: true, text: options[i].clone(), added: false },
            Outcome::Pick(i) => {
                self.add_tag_by_name(id, &options[i])?;
                cleared(true)
            }
            Outcome::UseText if tag_query(query).is_empty() => cleared(false),
            Outcome::UseText => {
                self.add_tag_by_name(id, query)?;
                cleared(true)
            }
        })
    }

    /// Clique numa linha da lista.
    pub fn tag_pick(&mut self, id: TaskId, name: &str) -> Result<(), DomainError> {
        self.add_tag_by_name(id, name)?;
        self.close_tag_list();
        Ok(())
    }

    pub fn calendar(&self) -> (String, Vec<CalDay>) {
        let selected = self.popover_task.and_then(|id| self.store.task(id)).and_then(|t| t.due).map(|d| d.date);
        (present::month_title(self.popover_month), present::calendar(self.popover_month, self.store.today(), selected))
    }

    pub fn popover_time(&self) -> String {
        self.popover_task
            .and_then(|id| self.store.task(id))
            .and_then(|t| t.due)
            .and_then(|d| d.time)
            .map(|t| t.format("%H:%M").to_string())
            .unwrap_or_default()
    }

    pub fn next_week_hint(&self) -> String {
        let today = self.store.today();
        present::short_date(present::next_monday(today), today)
    }

    // ---------- navegação ----------

    pub fn select_view(&mut self, view: View) {
        self.view = view;
        self.expanded = None;
        self.selected = None;
        self.adding = false;
        self.filter.clear();
        self.filter_open = false;
        self.show_done = false;
        self.popover_task = None;
        self.page = Page::Tasks;
    }

    pub fn open_settings(&mut self) {
        self.page = Page::Settings;
        self.popover_task = None;
    }

    pub fn toggle_help(&mut self) {
        self.help_open = !self.help_open;
    }

    /// Atalho permitido agora? Com o overlay aberto, só Esc e F1/?; nas configurações, nada que
    /// mexa na lista escondida (a tarefa selecionada continua lá, fora de vista).
    pub fn key_allowed(&self, action: KeyAction) -> bool {
        if self.help_open {
            return matches!(action, KeyAction::Escape | KeyAction::ToggleHelp);
        }
        match self.page {
            Page::Tasks => true,
            Page::Settings => matches!(
                action,
                KeyAction::Escape
                    | KeyAction::ToggleHelp
                    | KeyAction::OpenSettings
                    | KeyAction::Palette
                    | KeyAction::SelectNav(_)
                    | KeyAction::NewProject
            ),
        }
    }

    pub fn set_theme(&mut self, theme: ThemeMode) {
        self.store.set_theme(theme);
        self.flush();
    }

    pub fn set_agent_notifications(&mut self, on: bool) {
        self.store.set_agent_notifications(on);
        self.flush();
    }

    pub fn set_update_check(&mut self, on: bool) {
        self.store.set_update_check(on);
        self.flush();
    }

    // ---------- atualização ----------

    /// Começa uma verificação. Automática só se `should_check`; nunca duas ao mesmo tempo.
    pub fn begin_check(&mut self, manual: bool, now: DateTime<Utc>) -> bool {
        if self.check == CheckStatus::Checking || (!manual && !update::should_check(self.store.settings(), now)) {
            return false;
        }
        self.check = CheckStatus::Checking;
        self.check_manual = manual;
        true
    }

    pub fn finish_check(&mut self, result: Result<Release, UpdateError>) {
        if self.check != CheckStatus::Checking {
            return; // resposta atrasada ou repetida
        }
        match result {
            Ok(release) => {
                self.store.mark_update_checked();
                self.release = Some(release);
                self.check = if self.update_notice().is_some() { CheckStatus::Available } else { CheckStatus::UpToDate };
                self.flush();
            }
            Err(error) => {
                tracing::warn!(%error, "verificar atualização");
                self.check = if self.check_manual { CheckStatus::Failed } else { CheckStatus::Idle };
            }
        }
    }

    /// Versão nova a avisar (maior que a atual e que a dispensada).
    pub fn update_notice(&self) -> Option<&Release> {
        let dismissed = self.store.settings().update_dismissed.as_deref();
        self.release.as_ref().filter(|r| update::is_newer(&self.current_version, &r.version, dismissed))
    }

    pub fn dismiss_update(&mut self) {
        let Some(version) = self.update_notice().map(|r| r.version.to_string()) else { return };
        self.store.dismiss_update(version);
        if self.check == CheckStatus::Available {
            self.check = CheckStatus::Idle;
        }
        self.flush();
    }

    pub fn check_status_text(&self) -> String {
        match self.check {
            CheckStatus::Idle => String::new(),
            CheckStatus::Checking => "Verificando…".into(),
            CheckStatus::UpToDate => "Você está na versão mais recente".into(),
            CheckStatus::Available => self.update_notice().map(|r| format!("Versão {} disponível", r.version)).unwrap_or_default(),
            CheckStatus::Failed => "Não foi possível verificar".into(),
        }
    }

    pub fn toggle_expand(&mut self, id: TaskId) {
        self.expanded = if self.expanded == Some(id) { None } else { Some(id) };
        self.selected = Some(id);
        self.adding = false;
        self.popover_task = None;
    }

    pub fn move_selection(&mut self, delta: i32) {
        let keys: Vec<TaskId> = self.visible(&self.keep()).iter().map(|t| t.id).collect();
        self.selected = gus_list::step(&keys, self.selected.as_ref(), delta as isize, |id| !self.is_leaving(*id)).copied();
    }

    /// Esc fecha uma camada por vez: overlay de atalhos → configurações → captura → popover →
    /// tarefa aberta → filtro → seleção.
    pub fn escape(&mut self) {
        if self.help_open {
            self.help_open = false;
            return;
        }
        if self.page == Page::Settings {
            self.page = Page::Tasks;
            return;
        }
        if self.adding {
            self.adding = false;
        } else if self.popover_task.is_some() {
            self.popover_task = None;
        } else if self.expanded.is_some() {
            self.expanded = None;
        } else if self.filter_open {
            self.filter_open = false;
            self.filter.clear();
        } else {
            self.selected = None;
        }
    }

    pub fn toggle_filter(&mut self) {
        self.filter_open = !self.filter_open;
        if !self.filter_open {
            self.filter.clear();
        }
    }

    pub fn set_filter(&mut self, query: &str) {
        self.filter = query.to_string();
    }

    pub fn toggle_show_done(&mut self) {
        self.show_done = !self.show_done;
    }

    // ---------- tarefas ----------

    pub(crate) fn is_deleting(&self, id: TaskId) -> bool {
        self.exits.phase(&id) == Some(&Exit::Deleting)
    }

    pub(crate) fn accept_agent_task(&mut self, task: Task) {
        self.exits.cancel(&task.id);
        self.store.accept_committed_task(task);
        self.drop_stale_focus();
    }

    pub fn start_adding(&mut self) {
        self.adding = true;
        self.expanded = None;
        self.popover_task = None;
    }

    pub fn cancel_adding(&mut self) {
        self.adding = false;
    }

    pub(crate) fn capture(&mut self, view: View, input: &str) -> Result<TaskId, DomainError> {
        let id = self.store.capture_task(view, input)?;
        self.flush();
        Ok(id)
    }

    pub fn commit_new(&mut self, title: &str) -> Result<TaskId, DomainError> {
        let id = self.store.create_task(self.view, title)?;
        self.fresh = Some(id);
        self.flush();
        Ok(id)
    }

    pub fn edit_text(&mut self, id: TaskId, title: &str, notes: &str) -> Result<(), DomainError> {
        self.store.update_text(id, title, notes)?;
        self.flush();
        Ok(())
    }

    /// Retorna `true` se ficou concluída (a linha fica visível até o fim da animação de saída).
    pub fn toggle(&mut self, id: TaskId, now: Duration) -> Result<bool, DomainError> {
        let done = self.store.toggle_complete(id)?;
        // Apagar vence: alternar durante a animação de apagar não desfaz o apagar.
        if self.exits.phase(&id) != Some(&Exit::Deleting) {
            if done {
                self.exits.play(id, &COMPLETE_SCRIPT, now);
            } else {
                self.exits.cancel(&id);
            }
        }
        self.flush();
        Ok(done)
    }

    pub fn begin_delete(&mut self, id: TaskId, now: Duration) -> bool {
        if self.store.task(id).is_none() {
            return false;
        }
        self.exits.play(id, &DELETE_SCRIPT, now);
        true
    }

    /// Avança as animações até `now`. Cada item é uma tarefa que terminou de sair apagando:
    /// `Ok` se foi apagada (o desfazer a restaura), `Err` se o store recusou.
    pub fn advance(&mut self, now: Duration) -> Vec<Result<TaskId, DomainError>> {
        self.pulses.advance(now);
        let mut deleted = Vec::new();
        for change in self.exits.advance(now) {
            if change.to.is_some() {
                continue;
            }
            let id = change.key;
            if self.expanded == Some(id) {
                self.expanded = None;
            }
            if self.selected == Some(id) {
                self.selected = None;
            }
            if change.from == Exit::Deleting {
                deleted.push(self.store.delete_task(id).map(|()| {
                    self.deleted.insert(id);
                    id
                }));
            }
        }
        if !deleted.is_empty() {
            self.flush();
        }
        deleted
    }

    /// Próximo prazo de qualquer animação (o binding arma um único timer para ele).
    pub fn next_anim_deadline(&self) -> Option<Duration> {
        self.exits.next_deadline().into_iter().chain(self.pulses.next_deadline()).min()
    }

    pub fn undo(&mut self) -> bool {
        let undone = self.store.undo();
        if undone {
            // Conclusão desfeita no meio da saída: a linha fica. Quem está sendo apagada segue.
            let stale: Vec<TaskId> = self
                .exits
                .keys()
                .copied()
                .filter(|id| self.exits.phase(id) != Some(&Exit::Deleting) && !self.store.task(*id).is_some_and(|t| t.is_done()))
                .collect();
            for id in stale {
                self.exits.cancel(&id);
            }
            // Tarefa apagada que voltou: fica selecionada para o teclado continuar dela.
            let restored = self.deleted.iter().copied().find(|id| self.store.task(*id).is_some());
            if let Some(id) = restored {
                self.deleted.remove(&id);
                self.selected = Some(id);
            }
            self.flush();
        }
        undone
    }

    pub fn set_date(&mut self, id: TaskId, date: Option<NaiveDate>) -> Result<(), DomainError> {
        let time = self.store.task(id).ok_or(DomainError::TaskNotFound(id))?.due.and_then(|d| d.time);
        self.store.set_due(id, date.map(|date| Due { date, time }))?;
        self.flush();
        Ok(())
    }

    pub fn quick_date(&mut self, id: TaskId, quick: QuickDate) -> Result<(), DomainError> {
        let today = self.store.today();
        let date = match quick {
            QuickDate::Today => Some(today),
            QuickDate::Tomorrow => Some(today + Days::new(1)),
            QuickDate::NextWeek => Some(present::next_monday(today)),
            QuickDate::Clear => None,
        };
        self.set_date(id, date)
    }

    /// Vazio limpa a hora. `Ok(false)` = texto inválido, a hora anterior é mantida.
    pub fn set_time(&mut self, id: TaskId, text: &str) -> Result<bool, DomainError> {
        let due = self.store.task(id).ok_or(DomainError::TaskNotFound(id))?.due;
        if text.trim().is_empty() {
            self.store.set_due(id, due.map(|d| Due { time: None, ..d }))?;
            self.flush();
            return Ok(true);
        }
        let Some(time) = present::parse_time(text) else { return Ok(false) };
        let date = due.map(|d| d.date).unwrap_or_else(|| self.store.today());
        self.store.set_due(id, Some(Due { date, time: Some(time) }))?;
        self.flush();
        Ok(true)
    }

    // ---------- tags e mover ----------

    pub fn add_tag_by_name(&mut self, id: TaskId, name: &str) -> Result<(), DomainError> {
        let task = self.store.task(id).ok_or(DomainError::TaskNotFound(id))?;
        let project_id = task.project_id.ok_or(DomainError::TagProjectMismatch)?;
        let tag = self.store.ensure_tag(project_id, name)?;
        self.store.add_tag(id, tag)?;
        self.flush();
        Ok(())
    }

    pub fn remove_tag(&mut self, id: TaskId, tag: TagId) -> Result<(), DomainError> {
        self.store.remove_tag(id, tag)?;
        self.flush();
        Ok(())
    }

    pub fn remove_last_tag(&mut self, id: TaskId) -> Result<(), DomainError> {
        let last = self.store.task(id).ok_or(DomainError::TaskNotFound(id))?.tags.last().copied();
        match last {
            Some(tag) => self.remove_tag(id, tag),
            None => Ok(()),
        }
    }

    pub fn rename_tag(&mut self, tag: TagId, name: &str) -> Result<(), DomainError> {
        self.store.rename_tag(tag, name)?;
        self.flush();
        Ok(())
    }

    pub fn delete_tag(&mut self, tag: TagId) -> Result<(), DomainError> {
        self.store.delete_tag(tag)?;
        self.flush();
        Ok(())
    }

    pub fn move_task(&mut self, id: TaskId, to: Option<ProjectId>) -> Result<(), DomainError> {
        self.store.move_task(id, to)?;
        self.flush();
        Ok(())
    }

    // ---------- projetos ----------

    pub fn create_project(&mut self, name: &str) -> Result<ProjectId, DomainError> {
        let id = self.store.create_project(name)?;
        self.flush();
        self.select_view(View::Project(id));
        Ok(id)
    }

    pub fn rename_project(&mut self, id: ProjectId, name: &str) -> Result<(), DomainError> {
        self.store.rename_project(id, name)?;
        self.flush();
        Ok(())
    }

    /// `index` na paleta `PROJECT_COLORS`.
    pub fn set_project_color(&mut self, id: ProjectId, index: usize) -> Result<(), DomainError> {
        self.store.set_project_color(id, PROJECT_COLORS[index % PROJECT_COLORS.len()])?;
        self.flush();
        Ok(())
    }

    pub fn delete_project(&mut self, id: ProjectId) -> Result<usize, DomainError> {
        let removed = self.store.delete_project(id)?;
        if self.view == View::Project(id) {
            self.select_view(View::Today);
        }
        self.flush();
        Ok(removed)
    }

    // ---------- popover de data ----------

    pub fn open_popover(&mut self, id: TaskId) {
        let date = self.store.task(id).and_then(|t| t.due).map(|d| d.date).unwrap_or_else(|| self.store.today());
        self.popover_month = present::first_of_month(date);
        self.popover_task = Some(id);
        self.expanded = Some(id);
        self.selected = Some(id);
    }

    pub fn close_popover(&mut self) {
        self.popover_task = None;
    }

    pub fn shift_popover_month(&mut self, delta: i32) {
        self.popover_month = present::shift_month(self.popover_month, delta);
    }

    // ---------- relógio ----------

    /// Chamado a cada minuto. Retorna as tarefas cuja hora chegou desde `previous` (elas pulsam).
    pub fn tick(&mut self, previous: NaiveDateTime, anim_now: Duration) -> Vec<TaskId> {
        let now = self.store.now();
        self.drop_stale_focus(); // a virada do dia tira tarefas de Próximos
        if previous.date() != now.date() {
            return Vec::new();
        }
        let due_now: Vec<TaskId> = self
            .store
            .view(View::Today, &HashSet::new())
            .into_iter()
            .filter(|t| t.due.is_some_and(|d| d.date == now.date() && d.time.is_some_and(|tm| tm > previous.time() && tm <= now.time())))
            .map(|t| t.id)
            .collect();
        for id in &due_now {
            self.pulses.play(*id, &PULSE_SCRIPT, anim_now);
        }
        due_now
    }
}
