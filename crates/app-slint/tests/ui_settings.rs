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
    if cfg!(feature = "preview") {
        assert!(ui.global::<ray_task::Prefs>().get_preview());
        assert!(ElementHandle::find_by_accessible_label(&ui, "Verificar automaticamente").next().is_none());
    } else {
        click(&ui, "Verificar automaticamente");
        assert!(!binding.controller().store.settings().update_check);
    }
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
    let size = ui.window().size();
    palette.invoke_open(true);
    palette.invoke_dismiss();
    assert!(!palette.get_visible() && !palette.get_compact());
    assert_eq!(ui.window().size(), size);
    ui.window().set_minimized(false);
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

#[cfg(target_os = "linux")]
#[test]
fn kde_shortcuts_use_a_dedicated_entry_and_respect_conflicts() {
    use std::{fs, os::unix::fs::PermissionsExt};
    if std::env::var_os("RAY_TEST_SHORTCUT_CHILD").is_none() {
        let dir = tempfile::tempdir().unwrap();
        let helper = dir.path().join("gdbus");
        fs::write(
            &helper,
            r#"#!/bin/sh
[ -f "$HOME/offline" ] && exit 1
case "$*" in
  *isGlobalShortcutAvailable*) if [ -f "$HOME/conflict" ]; then echo '(false,)'; else echo '(true,)'; fi;;
  *setShortcut*) if [ -f "$HOME/error" ]; then echo '([],)'; else echo "(${12},)"; fi;;
  *) echo '()';;
esac
"#,
        )
        .unwrap();
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "kde_shortcuts_use_a_dedicated_entry_and_respect_conflicts"])
            .env("RAY_TEST_SHORTCUT_CHILD", "1")
            .env("HOME", dir.path())
            .env("PATH", dir.path())
            .env("XDG_CURRENT_DESKTOP", "KDE")
            .env("XDG_DATA_HOME", dir.path())
            .env("RAY_TASK_DATA_DIR", dir.path().join("pasta teste"))
            .output()
            .unwrap();
        assert!(result.status.success(), "{} {}", String::from_utf8_lossy(&result.stdout), String::from_utf8_lossy(&result.stderr));
        return;
    }
    i_slint_backend_testing::init_integration_test_with_system_time();
    let store = Store::new(Snapshot::default(), Box::new(FixedClock::at("2026-10-05 13:35")));
    let ui = AppWindow::new().unwrap();
    let _binding = bind::bind(&ui, Controller::new(store, Box::new(|_| {})), Box::new(|| {}));
    ui.show().unwrap();
    let pref = ui.global::<ray_task::Prefs>();
    let dir = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
    let file = dir.join("kglobalaccel/ray-task-palette.desktop");
    let configure = |index| {
        pref.invoke_configure_hotkey(index);
        let timer = slint::Timer::default();
        let start = std::time::Instant::now();
        let weak = ui.as_weak();
        timer.start(slint::TimerMode::Repeated, Duration::from_millis(5), move || {
            if !weak.unwrap().global::<ray_task::Prefs>().get_hotkey_busy() || start.elapsed() > Duration::from_secs(3) {
                slint::quit_event_loop().unwrap();
            }
        });
        slint::run_event_loop().unwrap();
        assert!(!pref.get_hotkey_busy());
    };
    assert!(pref.get_hotkey_supported());
    pref.invoke_configure_hotkey(0);
    assert!(!pref.get_hotkey_busy());
    for flag in ["offline", "error"] {
        fs::write(dir.join(flag), "").unwrap();
        configure(1);
        assert_eq!(pref.get_hotkey(), 0);
        assert!(!file.exists(), "falha inicial não deve deixar um atalho parcial");
        assert!(!pref.get_hotkey_status().is_empty());
        fs::remove_file(dir.join(flag)).unwrap();
    }
    configure(1);
    assert_eq!(pref.get_hotkey(), 1, "{}", pref.get_hotkey_status());
    let first = fs::read_to_string(&file).unwrap();
    assert!(first.contains(" --palette") && first.contains("pasta teste"));
    for flag in ["conflict", "error"] {
        fs::write(dir.join(flag), "").unwrap();
        configure(2);
        assert_eq!(pref.get_hotkey(), 1);
        assert_eq!(fs::read_to_string(&file).unwrap(), first);
        fs::remove_file(dir.join(flag)).unwrap();
    }
    configure(2);
    assert_eq!(pref.get_hotkey(), 2);
    configure(0);
    assert!(!file.exists());
    fs::write(&file, "externo").unwrap();
    configure(1);
    assert_eq!(fs::read_to_string(file).unwrap(), "externo");
    let other = AppWindow::new().unwrap();
    let store = Store::new(Snapshot::default(), Box::new(FixedClock::at("2026-10-05 13:35")));
    let _other_binding = bind::bind(&other, Controller::new(store, Box::new(|_| {})), Box::new(|| {}));
    assert!(!other.global::<ray_task::Prefs>().get_hotkey_supported());
    assert!(other.global::<ray_task::Prefs>().get_hotkey_status().contains("personalizado"));
}
