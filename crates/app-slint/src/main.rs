// No console window behind the app on Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::time::{Duration, Instant};

use ray_core::writer::{SqliteSink, Writer};
use ray_core::{db, Store, SystemClock};
use ray_task::controller::Controller;
use ray_task::paths::{self, LockError, Paths};
use ray_task::shortcut::Shortcut;
use ray_task::{backend, bind, logging, AppWindow};
use slint::ComponentHandle;

fn main() -> Result<(), slint::PlatformError> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let palette = args == ["--palette"];
    if !args.is_empty() && !palette {
        std::process::exit(ray_task::agent::run(args));
    }
    let started = Instant::now();
    let paths = Paths::from_env();
    if palette {
        match ray_task::agent::request_palette(&paths.db) {
            Ok(true) => return Ok(()),
            Ok(false) => {}
            Err(error) => return Err(slint::PlatformError::Other(error)),
        }
    }
    let _log = logging::init(&paths.log_dir);
    // RAM budget, spec §1: renderer de software por padrão; SLINT_BACKEND do usuário vence.
    // Antes de qualquer chamada ao Slint; depois do log, para registrar uma falha.
    if let Some(name) = backend::default_backend(std::env::var_os("SLINT_BACKEND").as_deref()) {
        if let Err(e) = slint::BackendSelector::new().backend_name(name.into()).select() {
            tracing::error!(%e, backend = name, "selecionar renderer");
            return Err(e);
        }
    }
    let ui = AppWindow::new()?;
    // O compositor associa a janela ao ray-task.desktop pelo ID antes de mostrá-la.
    #[cfg(target_os = "linux")]
    slint::set_xdg_app_id("ray-task")?;
    #[cfg(target_os = "macos")]
    set_dock_icon();

    run_window(ui, &paths, started, Shortcut::from_env(), palette)
}

fn run_window(
    ui: AppWindow,
    paths: &Paths,
    started: Instant,
    shortcut: Option<Shortcut>,
    palette: bool,
) -> Result<(), slint::PlatformError> {
    let (_owner, _lock, conn, snapshot) = match open_desktop(paths) {
        Ok(opened) => opened,
        Err(message) => {
            tracing::error!(%message, path = %paths.db.display(), "abrir banco");
            return fatal(&ui, message);
        }
    };
    if let Some(shortcut) = shortcut {
        match shortcut.ensure() {
            Ok(outcome) => tracing::debug!(?outcome, "atalho no menu"),
            Err(e) => tracing::warn!(%e, "criar atalho no menu"),
        }
    }

    let weak = ui.as_weak();
    let writer = Writer::spawn(SqliteSink(conn), move |event| {
        let _ = weak.upgrade_in_event_loop(move |ui| bind::show_writer_event(&ui, &event));
    });
    let handle = writer.handle();
    let retry = writer.handle();
    let controller = Controller::new(Store::new(snapshot, Box::new(SystemClock)), Box::new(move |ops| handle.send(ops)));
    let mut binding = bind::bind(&ui, controller, Box::new(move || retry.retry()));
    #[cfg(unix)]
    let _listener = {
        let weak = ui.as_weak();
        ray_task::agent::Listener::start(&paths.db, move || {
            weak.upgrade_in_event_loop(|ui| ui.global::<ray_task::Actions>().invoke_agent_request()).is_ok()
        })
        .map_err(|e| tracing::debug!(%e, "usando temporizador para comandos locais"))
    };
    binding.start_agent_commands(&paths.db, writer.handle());
    if cfg!(feature = "preview") {
        // As tarefas criadas por MCP sem projeto aparecem na Entrada.
        ui.global::<ray_task::Actions>().invoke_select_nav(2);
    } else {
        binding.start_update_checks(std::sync::Arc::new(ray_task::update::fetch));
    }
    ui.invoke_focus_root();
    if palette {
        ui.global::<ray_task::Launcher>().invoke_open(true);
    }
    tracing::info!(ms = started.elapsed().as_millis() as u64, "pronto");

    ui.run()?;
    drop(binding);
    match writer.shutdown(Duration::from_secs(2)) {
        Some(0) => {}
        Some(pending) => tracing::error!(pending, "gravações não concluídas ao fechar"),
        None => tracing::error!("a fila de gravação não terminou em 2 s"),
    }
    Ok(())
}

fn open_desktop(paths: &Paths) -> Result<(paths::InstanceLock, paths::InstanceLock, db::Connection, ray_core::Snapshot), String> {
    let _gate = paths::command_gate(&paths.db).map_err(|e| format!("Não foi possível abrir a pasta de tarefas: {e}"))?;
    let lock = |path: &std::path::Path| {
        paths::acquire_lock(path).map_err(|e| match e {
            LockError::AlreadyRunning => "O ray-task já está aberto em outra janela.".into(),
            LockError::Io(e) => format!("Não foi possível criar o lock em {}:\n{e}", path.display()),
        })
    };
    let owner = lock(&paths.db.with_extension("owner"))?;
    let legacy = lock(&paths.lock)?;
    // Nenhum cliente pode publicar enquanto o gate está fechado.
    let _ = std::fs::remove_file(paths.db.with_extension("request"));
    let (conn, snapshot) = db::open(&paths.db)
        .and_then(|conn| db::load(&conn).map(|snapshot| (conn, snapshot)))
        .map_err(|e| format!("Não foi possível abrir o banco de dados:\n{}\n\n{e}", paths.db.display()))?;
    Ok((owner, legacy, conn, snapshot))
}

#[cfg(target_os = "macos")]
fn set_dock_icon() {
    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {
        fn ray_task_set_dock_icon(png: *const u8, length: usize);
    }
    let png = include_bytes!("../assets/icon/ray-task-512.png");
    // SAFETY: a thread principal já inicializou o AppKit e o PNG é estático.
    unsafe { ray_task_set_dock_icon(png.as_ptr(), png.len()) }
}

fn fatal(ui: &AppWindow, message: String) -> Result<(), slint::PlatformError> {
    ui.set_fatal_error(message.into());
    ui.run()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ray_task::Actions;

    #[test]
    fn desktop_startup_excludes_another_window_and_flushes_on_exit() {
        i_slint_backend_testing::init_integration_test_with_mock_time();
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths { db: dir.path().join("ray-task.db"), lock: dir.path().join("ray-task.lock"), log_dir: dir.path().join("logs") };
        let log = logging::init(&paths.log_dir).unwrap();
        let stale = paths.db.with_extension("request");
        std::fs::write(&stale, "stale before startup").unwrap();
        let ui = AppWindow::new().unwrap();
        let weak = ui.as_weak();
        let lock = paths.lock.clone();
        weak.upgrade_in_event_loop(move |ui| {
            assert!(matches!(paths::acquire_lock(&lock), Err(LockError::AlreadyRunning)));
            let actions = ui.global::<Actions>();
            actions.invoke_new_task();
            actions.invoke_commit_new("Antes de fechar".into());
            slint::quit_event_loop().unwrap();
        })
        .unwrap();
        let shortcut = Shortcut::from_env().map(|mut s| {
            s.data_dir = dir.path().join("menu");
            s
        });
        run_window(ui, &paths, Instant::now(), shortcut, false).unwrap();
        assert!(!stale.exists());
        let opened = open_desktop(&paths).unwrap();
        assert_eq!(opened.3.tasks[0].title, "Antes de fechar");
        assert!(open_desktop(&paths).is_err());
        drop(opened);
        drop(log);
        assert!(paths.log_dir.join("ray-task.log").exists());
    }
}
