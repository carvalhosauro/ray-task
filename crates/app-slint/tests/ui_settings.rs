use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use i_slint_backend_testing::ElementHandle;
use ray_core::{FixedClock, Settings, Snapshot, Store, ThemeMode, View, WriteOp};
use ray_task::bind;
use ray_task::controller::{Controller, Page};
use ray_task::{Actions, AppWindow, Theme};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, Model, SharedString};

fn ms(n: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(n));
}

fn tap(ui: &AppWindow, key: impl Into<SharedString>) {
    let key: SharedString = key.into();
    ui.window().dispatch_event(WindowEvent::KeyPressed { text: key.clone() });
    ui.window().dispatch_event(WindowEvent::KeyReleased { text: key });
    ms(20);
}

fn ctrl(ui: &AppWindow, key: impl Into<SharedString>) {
    let control: SharedString = Key::Control.into();
    ui.window().dispatch_event(WindowEvent::KeyPressed { text: control.clone() });
    tap(ui, key);
    ui.window().dispatch_event(WindowEvent::KeyReleased { text: control });
}

fn click(ui: &AppWindow, label: &str) {
    let found: Vec<_> = ElementHandle::find_by_accessible_label(ui, label).collect();
    assert_eq!(found.len(), 1, "um elemento com o rótulo {label:?}");
    found[0].invoke_accessible_default_action();
}

#[test]
fn settings_page_switches_theme_and_persists_it() {
    i_slint_backend_testing::init_no_event_loop();
    let sent = Rc::new(RefCell::new(Vec::<WriteOp>::new()));
    let sink = sent.clone();
    let store = Store::new(Snapshot::default(), Box::new(FixedClock::at("2026-10-05 13:35")));
    let ui = AppWindow::new().unwrap();
    let binding = bind::bind(&ui, Controller::new(store, Box::new(move |ops| sink.borrow_mut().extend(ops))), Box::new(|| {}));
    ui.show().unwrap();
    ui.invoke_focus_root();

    ctrl(&ui, ",");
    ms(100);
    assert_eq!(ui.get_page(), 1);
    assert_eq!(ui.get_selected_nav(), -1, "nenhuma visão marcada nas configurações");

    click(&ui, "Escuro");
    assert_eq!(ui.global::<Theme>().get_mode(), 2);
    assert!(ui.global::<Theme>().get_dark());
    assert_eq!(binding.controller().store.settings().theme, ThemeMode::Dark);
    assert!(sent.borrow().contains(&WriteOp::SetSetting { key: "theme", value: "dark".into() }));

    click(&ui, "Claro");
    assert!(!ui.global::<Theme>().get_dark());

    tap(&ui, Key::Escape);
    assert_eq!(ui.get_page(), 0);
    assert_eq!(binding.controller().page, Page::Tasks);
}

#[test]
fn saved_theme_is_applied_before_the_window_shows() {
    i_slint_backend_testing::init_no_event_loop();
    let snapshot = Snapshot { settings: Settings { theme: ThemeMode::Dark, ..Settings::default() }, ..Snapshot::default() };
    let store = Store::new(snapshot, Box::new(FixedClock::at("2026-10-05 13:35")));
    let ui = AppWindow::new().unwrap();
    let _binding = bind::bind(&ui, Controller::new(store, Box::new(|_| {})), Box::new(|| {}));
    assert_eq!(ui.global::<Theme>().get_mode(), 2);
    assert!(ui.global::<Theme>().get_dark());
}

#[test]
fn delete_on_the_settings_page_does_not_touch_the_hidden_task() {
    i_slint_backend_testing::init_no_event_loop();
    let mut store = Store::new(Snapshot::default(), Box::new(FixedClock::at("2026-10-05 13:35")));
    store.create_task(View::Today, "Comprar pão").unwrap();
    store.take_ops();
    let ui = AppWindow::new().unwrap();
    let binding = bind::bind(&ui, Controller::new(store, Box::new(|_| {})), Box::new(|| {}));
    ui.show().unwrap();
    ui.invoke_focus_root();
    ms(50);

    tap(&ui, Key::DownArrow);
    assert!(binding.controller().selected.is_some());
    ui.global::<Actions>().invoke_open_settings();
    ms(100);
    tap(&ui, Key::Delete);
    ms(300);
    assert_eq!(ui.get_tasks().row_count(), 1, "a tarefa escondida continua lá");
}

#[test]
fn update_check_switch_persists() {
    i_slint_backend_testing::init_no_event_loop();
    let store = Store::new(Snapshot::default(), Box::new(FixedClock::at("2026-10-05 13:35")));
    let ui = AppWindow::new().unwrap();
    let binding = bind::bind(&ui, Controller::new(store, Box::new(|_| {})), Box::new(|| {}));
    ui.show().unwrap();
    ui.global::<Actions>().invoke_open_settings();
    ms(100);
    assert!(!binding.controller().store.settings().agent_notifications);
    click(&ui, "Notificações de agentes");
    assert!(binding.controller().store.settings().agent_notifications);
    click(&ui, "Verificar automaticamente");
    assert!(!binding.controller().store.settings().update_check);
}

#[test]
fn filter_action_on_settings_goes_back_to_the_list_with_the_filter_open() {
    i_slint_backend_testing::init_no_event_loop();
    let store = Store::new(Snapshot::default(), Box::new(FixedClock::at("2026-10-05 13:35")));
    let ui = AppWindow::new().unwrap();
    let _binding = bind::bind(&ui, Controller::new(store, Box::new(|_| {})), Box::new(|| {}));
    ui.show().unwrap();
    ui.global::<Actions>().invoke_open_settings();
    ms(100);
    ui.global::<Actions>().invoke_toggle_filter();
    ms(100);
    assert_eq!(ui.get_page(), 0, "sai das configurações em vez de filtrar a lista escondida");
    assert!(ui.get_filter_visible());
}

#[test]
fn palette_keyboard_search_capture_and_shortcuts() {
    i_slint_backend_testing::init_no_event_loop();
    let mut store = Store::new(Snapshot::default(), Box::new(FixedClock::at("2026-10-05 13:35")));
    let project = store.create_project("Equipe").unwrap();
    let id = store.create_task(View::Project(project), "Implementar autenticação").unwrap();
    store.set_claim(id, "codex", true).unwrap();
    store.set_blocked(id, "codex", Some("Sem acesso")).unwrap();
    store.take_ops();
    let ui = AppWindow::new().unwrap();
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = sent.clone();
    let binding = bind::bind(&ui, Controller::new(store, Box::new(move |ops| sink.borrow_mut().extend(ops))), Box::new(|| {}));
    ui.show().unwrap();
    ui.invoke_focus_root();
    let palette = ui.global::<ray_task::Launcher>();
    ctrl(&ui, "k");
    ms(50);
    assert!(palette.get_visible());
    assert_eq!(palette.get_rows().row_data(0).unwrap().detail, "Codex · Bloqueada");
    tap(&ui, Key::UpArrow);
    assert_eq!(palette.get_current() as usize, palette.get_rows().row_count() - 1);
    tap(&ui, Key::DownArrow);
    assert_eq!(palette.get_current(), 0);
    for ch in ["a", "u", "t", "c"] {
        tap(&ui, ch);
    }
    assert_eq!(palette.get_rows().row_count(), 2);
    tap(&ui, Key::Return);
    assert!(!palette.get_visible());
    assert_eq!(binding.controller().view, View::Project(project));
    assert_eq!(binding.controller().expanded, Some(id));

    click(&ui, "Buscar tarefas e comandos");
    ms(50);
    tap(&ui, "Revisar checkout amanhã 14h #backend");
    let creation = palette.get_rows().row_data(0).unwrap();
    assert_eq!(creation.title, "Criar “Revisar checkout”");
    assert_eq!(creation.detail, "06/10 · 14:00 · #backend");
    ctrl(&ui, Key::Return);
    assert!(!palette.get_visible());
    let new_id = binding.controller().expanded.unwrap();
    let task = binding.controller().store.task(new_id).unwrap().clone();
    assert_eq!(task.title, "Revisar checkout");
    assert_eq!(task.project_id, Some(project));
    assert_eq!(task.due.unwrap().date.to_string(), "2026-10-06");
    assert_eq!(binding.controller().store.tag(task.tags[0]).unwrap().name, "backend");
    assert!(matches!(sent.borrow().as_slice(), [WriteOp::UpsertTag(_), WriteOp::UpsertTask(_)]));

    ctrl(&ui, "k");
    ms(50);
    tap(&ui, Key::Tab);
    assert_eq!(palette.get_destination(), "Hoje");
    tap(&ui, Key::Escape);
    assert!(!palette.get_visible());
    assert_eq!(binding.controller().expanded, Some(new_id));
    palette.invoke_open(true);
    assert!(palette.get_compact());
    palette.invoke_search("config".into());
    palette.invoke_pick(0);
    ms(100);
    assert!(!palette.get_compact());
    assert_eq!(ui.get_page(), 1);
    ctrl(&ui, "k");
    palette.invoke_search("entrada".into());
    palette.invoke_pick(0);
    assert_eq!(binding.controller().view, View::Inbox);
    palette.invoke_open(false);
    palette.invoke_search("atalhos".into());
    palette.invoke_pick(0);
    assert!(ui.get_help_open());
    palette.invoke_open(false);
    assert!(!palette.get_visible());
    ui.global::<Actions>().invoke_escape();
    palette.invoke_open(false);
    palette.invoke_search("nova tarefa".into());
    palette.invoke_pick(0);
    assert!(ui.get_adding());
    ui.global::<Actions>().invoke_escape();
    palette.invoke_open(false);
    palette.invoke_search("novo projeto".into());
    palette.invoke_pick(0);
    assert!(ui.get_prompt_visible());
}
