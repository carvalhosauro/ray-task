//! A paleta compartilha o Store da janela. O índice visual aponta para um ID estável.
use std::cell::RefCell;
use std::rc::Rc;

use ray_core::{capture, TaskId, View};
use slint::{ComponentHandle, LogicalSize, ModelRc, PhysicalSize, VecModel};

use crate::bind::{self, Shared};
use crate::controller::Controller;
use crate::fuzzy::Query;
use crate::{Actions, AppWindow, Launcher, PaletteRow};

#[derive(Clone, Copy, PartialEq)]
enum Choice {
    Task(TaskId),
    View(View),
    Create,
    History,
    Settings,
    Help,
    Project,
    New,
}

struct State {
    query: String,
    destination: View,
    choices: Vec<Choice>,
    restore: Option<(PhysicalSize, bool)>,
}

fn row(kind: &str, title: &str, detail: &str) -> PaletteRow {
    PaletteRow { kind: kind.into(), title: title.into(), detail: detail.into() }
}

// A consulta não precisa recalcular as contagens da barra lateral a cada tecla.
fn destinations(c: &Controller) -> impl Iterator<Item = (View, &str)> {
    [(View::Today, "Hoje"), (View::Upcoming, "Próximos"), (View::Inbox, "Entrada")]
        .into_iter()
        .chain(c.store.projects().iter().map(|p| (View::Project(p.id), p.name.as_str())))
}

fn results(c: &Controller, text: &str, destination: View) -> Vec<(Choice, PaletteRow)> {
    let text = text.trim();
    let query = Query::new(text);
    let mut tasks: Vec<_> =
        c.store.open_tasks().filter(|t| !c.is_deleting(t.id)).filter_map(|t| query.score(&t.title).map(|score| (score, t))).collect();
    let limit = if text.is_empty() { 4 } else { 24 };
    let order = |(score, t): &(i32, &ray_core::Task)| std::cmp::Reverse((*score, t.updated_at, t.id));
    if tasks.len() > limit {
        tasks.select_nth_unstable_by_key(limit, order);
        tasks.truncate(limit);
    }
    tasks.sort_unstable_by_key(order);
    let mut rows = vec![];
    for (_, t) in tasks {
        let project = t.project_id.and_then(|id| c.store.project(id)).map_or("Entrada", |p| &p.name);
        let detail = match t.claimed_by.as_deref() {
            Some(agent) => {
                format!("{} · {}", crate::present::agent_name(agent), if t.blocked_reason.is_some() { "Bloqueada" } else { project })
            }
            None => project.to_string(),
        };
        rows.push((Choice::Task(t.id), row(if t.blocked_reason.is_some() { "blocked" } else { "task" }, &t.title, &detail)));
    }
    for (choice, kind, title, hint) in [
        (Choice::History, "history", "Atividade recente", "Histórico"),
        (Choice::New, "create", "Nova tarefa", "Ctrl N"),
        (Choice::Project, "create", "Novo projeto", "Ctrl Shift N"),
        (Choice::Settings, "settings", "Configurações", "Ctrl ,"),
        (Choice::Help, "help", "Atalhos de teclado", "F1"),
    ] {
        if query.score(title).is_some() {
            rows.push((choice, row(kind, title, hint)));
        }
    }
    for (view, label) in destinations(c) {
        if query.score(label).is_some() {
            let hint = if matches!(view, View::Project(_)) { "Projeto" } else { "Lista" };
            rows.push((Choice::View(view), row("view", label, hint)));
        }
    }
    if !text.is_empty() {
        let capture = capture::parse(text, c.store.today(), destination);
        let mut details = vec![];
        if let Some(due) = capture.due {
            details.push(due.date.format("%d/%m").to_string());
            if let Some(time) = due.time {
                details.push(time.format("%H:%M").to_string());
            }
        }
        details.extend(capture.tags.iter().map(|tag| format!("#{tag}")));
        rows.insert(rows.len().min(4), (Choice::Create, row("create", &format!("Criar “{}”", capture.title), &details.join(" · "))));
    }
    rows
}

impl State {
    // Esc na paleta global devolve o foco ao sistema. Ao escolher um resultado,
    // a janela completa continua visível para mostrar a tarefa ou comando.
    fn close(&mut self, ui: &AppWindow, cancel: bool) {
        let palette = ui.global::<Launcher>();
        palette.set_visible(false);
        if palette.get_compact() {
            palette.set_compact(false);
            let window = ui.window();
            if let Some((size, maximized)) = self.restore.take() {
                window.set_size(size);
                window.set_maximized(maximized);
                if cancel {
                    window.set_minimized(true);
                }
            } else if cancel {
                let _ = ui.hide();
            } else {
                window.set_size(LogicalSize::new(960., 640.));
            }
        }
        ui.invoke_focus_root();
    }

    fn render(&mut self, ui: &AppWindow, c: &Controller) {
        let palette = ui.global::<Launcher>();
        let (choices, rows): (Vec<_>, Vec<_>) = results(c, &self.query, self.destination).into_iter().unzip();
        self.choices = choices;
        palette.set_create_index(self.choices.iter().position(|x| *x == Choice::Create).map_or(-1, |i| i as i32));
        palette.set_rows(ModelRc::new(VecModel::from(rows)));
        palette.set_current(0);
        if let Some((_, label)) = destinations(c).find(|(view, _)| *view == self.destination) {
            palette.set_destination(label.into());
        }
    }
}

pub(crate) fn wire(ui: &AppWindow, s: &Rc<Shared>) {
    let launcher = ui.global::<Launcher>();
    let state = Rc::new(RefCell::new(State { query: String::new(), destination: View::Inbox, choices: vec![], restore: None }));
    let shared = s.clone();
    let model = state.clone();
    launcher.on_open(move |compact| {
        let Some(ui) = shared.ui.upgrade() else { return };
        let palette = ui.global::<Launcher>();
        if bind::dialog_open(&shared) || ui.get_help_open() || ui.global::<Actions>().get_activity_id() >= 0 || palette.get_visible() {
            return;
        }
        let mut state = model.borrow_mut();
        let c = shared.ctrl.borrow();
        state.destination = c.view;
        state.query.clear();
        state.render(&ui, &c);
        if compact {
            let window = ui.window();
            if window.is_visible() {
                state.restore = Some((window.size(), window.is_maximized()));
                window.set_maximized(false);
                window.set_size(LogicalSize::new(640., 420.));
            }
            palette.set_compact(true);
        }
        palette.set_visible(true);
    });
    let shared = s.clone();
    let model = state.clone();
    launcher.on_search(move |text| {
        let Some(ui) = shared.ui.upgrade() else { return };
        let mut state = model.borrow_mut();
        state.query = text.to_string();
        state.render(&ui, &shared.ctrl.borrow());
    });
    let shared = s.clone();
    let model = state.clone();
    launcher.on_cycle(move || {
        let Some(ui) = shared.ui.upgrade() else { return };
        let mut state = model.borrow_mut();
        let c = shared.ctrl.borrow();
        let mut nav = destinations(&c);
        nav.find(|(view, _)| *view == state.destination);
        state.destination = nav.next().map_or(View::Today, |(view, _)| view);
        state.render(&ui, &c);
        let palette = ui.global::<Launcher>();
        palette.set_current(palette.get_create_index().max(0));
    });
    let weak = ui.as_weak();
    let model = state.clone();
    launcher.on_step(move |delta| {
        let Some(ui) = weak.upgrade() else { return };
        let palette = ui.global::<Launcher>();
        let size = model.borrow().choices.len() as i32;
        if size > 0 {
            palette.set_current((palette.get_current() + delta).rem_euclid(size));
        }
    });
    let weak = ui.as_weak();
    let model = state.clone();
    launcher.on_dismiss(move || {
        let Some(ui) = weak.upgrade() else { return };
        model.borrow_mut().close(&ui, true);
    });
    let shared = s.clone();
    launcher.on_pick(move |index| {
        let Some(ui) = shared.ui.upgrade() else { return };
        if !ui.global::<Launcher>().get_visible() {
            return;
        }
        let actions = ui.global::<Actions>();
        let mut model = state.borrow_mut();
        let Some(&choice) = model.choices.get(index as usize) else { return };
        let destination = model.destination;
        let query = model.query.clone();
        model.close(&ui, false);
        drop(model);
        match choice {
            Choice::Task(_) | Choice::Create => {
                let id = if let Choice::Task(id) = choice {
                    id
                } else {
                    let Some(id) = bind::log_err(shared.ctrl.borrow_mut().capture(destination, &query), "captura rápida") else { return };
                    id
                };
                bind::update(&shared, |c| {
                    let Some(task) = c.store.task(id).filter(|t| !t.is_done() && !c.is_deleting(id)) else { return };
                    let view = task.project_id.map(View::Project).unwrap_or(View::Inbox);
                    c.select_view(view);
                    c.toggle_expand(id);
                });
                bind::reveal(&shared, id);
            }
            Choice::View(view) => bind::update(&shared, |c| c.select_view(view)),
            Choice::New => {
                bind::update(&shared, |c| c.select_view(destination));
                actions.invoke_new_task();
            }
            Choice::Project => actions.invoke_new_project(),
            Choice::History => actions.invoke_show_activity(0),
            Choice::Settings => actions.invoke_open_settings(),
            Choice::Help => actions.invoke_toggle_help(),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use ray_core::{FixedClock, Snapshot, Store};

    fn controller(count: usize) -> Controller {
        let mut store = Store::new(Snapshot::default(), Box::new(FixedClock::at("2026-10-05 13:35")));
        for i in 0..count {
            store.create_task(View::Inbox, &format!("Implementar autenticação no serviço {i}")).unwrap();
        }
        Controller::new(store, Box::new(|_| {}))
    }

    #[test]
    fn limits_matches_and_keeps_creation_reachable() {
        let c = controller(40);
        let rows = results(&c, "autc", View::Inbox);
        assert_eq!(rows.iter().filter(|(action, _)| matches!(action, Choice::Task(_))).count(), 24);
        assert!(rows[4].0 == Choice::Create);
        assert!(rows[0].0 == Choice::Task(40));
        let empty = results(&c, "", View::Today);
        assert_eq!(empty[4].1.title, "Atividade recente");
    }

    #[test]
    #[ignore = "medir com cargo test --release -p ray-task --lib search_10000 -- --ignored --nocapture"]
    fn search_10000() {
        let c = controller(10_000);
        let mut times = vec![];
        for i in 0..51 {
            let start = std::time::Instant::now();
            std::hint::black_box(results(&c, ["autc", "servico", "nada encontrado"][i % 3], View::Inbox));
            times.push(start.elapsed());
        }
        times.sort();
        println!("10 mil tarefas, mediana {:?}, p95 {:?}", times[25], times[48]);
        assert!(times[25] < std::time::Duration::from_millis(5));
    }
}
