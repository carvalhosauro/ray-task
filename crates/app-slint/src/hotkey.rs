//! Atalho global opcional. O sistema inicia a mesma paleta mesmo com o aplicativo fechado.
use std::path::{Path, PathBuf};

use slint::ComponentHandle;

use crate::{AppWindow, Prefs};

const MANUAL: &str = "Associe ray-task --palette a um atalho nas configurações do sistema.";
const FAILED: &str = "Não foi possível configurar o atalho. Verifique as permissões do sistema.";
type Result<T> = std::result::Result<T, &'static str>;

pub(crate) fn wire(ui: &AppWindow) {
    let prefs = ui.global::<Prefs>();
    let Some(path) = platform::path() else {
        prefs.set_hotkey_status(MANUAL.into());
        return;
    };
    let Ok(current) = platform::current(&path) else {
        prefs.set_hotkey_status("Atalho personalizado encontrado. Altere-o pelo sistema.".into());
        return;
    };
    prefs.set_hotkey_supported(true);
    prefs.set_hotkey(current);
    let weak = ui.as_weak();
    prefs.on_configure_hotkey(move |index| {
        let Some(ui) = weak.upgrade() else { return };
        let prefs = ui.global::<Prefs>();
        if !(0..=2).contains(&index) || prefs.get_hotkey_busy() || index == prefs.get_hotkey() {
            return;
        }
        prefs.set_hotkey_busy(true);
        prefs.set_hotkey_status("Configurando…".into());
        let path = path.clone();
        let weak = ui.as_weak();
        let spawn = std::thread::Builder::new().name("ray-task-hotkey".into()).spawn(move || {
            let result = platform::configure(&path, index);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                let prefs = ui.global::<Prefs>();
                prefs.set_hotkey_busy(false);
                match result {
                    Ok(()) => {
                        prefs.set_hotkey(index);
                        prefs.set_hotkey_status(if index == 0 { "Atalho desativado." } else { "Atalho configurado." }.into());
                    }
                    Err(message) => prefs.set_hotkey_status(message.into()),
                }
            });
        });
        if spawn.is_err() {
            prefs.set_hotkey_busy(false);
            prefs.set_hotkey_status(FAILED.into());
        }
    });
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    const ID: &str = "ray-task-palette.desktop";
    const ACTION: &str = "['ray-task-palette.desktop','_launch','ray-task','Paleta']";
    // Qt::CTRL | Qt::ALT | Qt::Key_K / Qt::Key_R.
    const KEYS: [i32; 3] = [0, 0x0c00004b, 0x0c000052];

    pub fn path() -> Option<PathBuf> {
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").ok()?;
        if !desktop.split(':').any(|d| d.eq_ignore_ascii_case("KDE")) {
            return None;
        }
        Some(dirs::data_dir()?.join("kglobalaccel").join(ID))
    }

    fn entry(index: i32) -> Result<String> {
        use crate::shortcut::quote_exec;
        let exe = std::env::current_exe().map_err(|_| FAILED)?;
        let mut command = String::new();
        if let Some(dir) = std::env::var_os("RAY_TASK_DATA_DIR").filter(|s| !s.is_empty()) {
            let dir = std::path::absolute(dir).map_err(|_| FAILED)?;
            let var = quote_exec(&format!("RAY_TASK_DATA_DIR={}", dir.to_str().ok_or(FAILED)?));
            command = format!("/usr/bin/env RAY_TASK_NO_SHORTCUT=1 {var} ");
        }
        command.push_str(&quote_exec(exe.to_str().ok_or(FAILED)?));
        if command.contains(['\n', '\r']) {
            return Err(FAILED);
        }
        Ok(format!("[Desktop Entry]\nType=Application\nName=ray-task · Paleta\nIcon=ray-task\nNoDisplay=true\nX-KDE-GlobalAccel-CommandShortcut=true\nX-RayTask-Key={index}\nExec={command} --palette\n"))
    }

    pub fn current(path: &Path) -> Result<i32> {
        if !path.try_exists().map_err(|_| FAILED)? {
            return Ok(0);
        }
        let data = fs::read_to_string(path).map_err(|_| FAILED)?;
        (1..=2).find(|i| entry(*i).as_ref() == Ok(&data)).ok_or(FAILED)
    }

    fn call(method: &str, args: &[&str]) -> Result<String> {
        let output = Command::new("gdbus")
            .args(["call", "--session", "--timeout", "3", "--dest", "org.kde.kglobalaccel", "--object-path", "/kglobalaccel", "--method"])
            .arg(format!("org.kde.KGlobalAccel.{method}"))
            .args(args)
            .output()
            .map_err(|_| FAILED)?;
        if !output.status.success() {
            return Err(FAILED);
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    fn set(index: i32) -> Result<()> {
        let keys = format!("[{}]", KEYS[index as usize]);
        call("doRegister", &[ACTION])?;
        // SetPresent | NoAutoloading. Não aceitar uma associação parcial ou em conflito.
        if call("setShortcut", &[ACTION, &keys, "6"])? != format!("({keys},)") {
            return Err(FAILED);
        }
        Ok(())
    }

    pub fn configure(path: &Path, index: i32) -> Result<()> {
        let old = current(path)?;
        if old == index {
            return Ok(());
        }
        if index == 0 {
            call("unregister", &[ID, "_launch"])?;
            return fs::remove_file(path).map_err(|_| FAILED);
        }
        if call("isGlobalShortcutAvailable", &[&KEYS[index as usize].to_string(), ID])? != "(true,)" {
            return Err("Atalho em uso. Escolha outra combinação.");
        }
        let parent = path.parent().ok_or(FAILED)?;
        fs::create_dir_all(parent).map_err(|_| FAILED)?;
        let tmp = path.with_extension("tmp");
        let file = fs::File::create_new(&tmp).map_err(|_| FAILED)?;
        let save = || -> std::io::Result<()> {
            use std::io::Write;
            (&file).write_all(entry(index).map_err(std::io::Error::other)?.as_bytes())?;
            file.set_permissions(fs::Permissions::from_mode(0o700))?;
            fs::rename(&tmp, path)
        };
        if save().is_err() {
            let _ = fs::remove_file(tmp);
            return Err(FAILED);
        }
        if let Err(error) = set(index) {
            if old == 0 {
                let _ = call("unregister", &[ID, "_launch"]);
                let _ = fs::remove_file(path);
            } else {
                let _ = fs::write(path, entry(old)?);
                let _ = set(old);
            }
            return Err(error);
        }
        Ok(())
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use mslnk::{HotkeyKey, HotkeyModifiers, ShellLink};
    use std::fs;

    pub fn path() -> Option<PathBuf> {
        if std::env::var_os("RAY_TASK_DATA_DIR").is_some() {
            return None;
        }
        Some(dirs::data_dir()?.join(r"Microsoft\Windows\Start Menu\Programs\ray-task-palette.lnk"))
    }

    pub fn current(path: &Path) -> Result<i32> {
        if !path.try_exists().map_err(|_| FAILED)? {
            return Ok(0);
        }
        let bytes = fs::read(path).map_err(|_| FAILED)?;
        let args: Vec<_> = "--palette".encode_utf16().flat_map(u16::to_le_bytes).collect();
        if !bytes.windows(args.len()).any(|w| w == args) {
            return Err(FAILED);
        }
        match bytes.get(64..66) {
            Some([b'K', 6]) => Ok(1),
            Some([b'R', 6]) => Ok(2),
            _ => Err(FAILED),
        }
    }

    pub fn configure(path: &Path, index: i32) -> Result<()> {
        if current(path)? == index {
            return Ok(());
        }
        if index == 0 {
            return fs::remove_file(path).map_err(|_| FAILED);
        }
        let mut link = ShellLink::new(std::env::current_exe().map_err(|_| FAILED)?).map_err(|_| FAILED)?;
        link.set_arguments(Some("--palette".into()));
        let key = link.header_mut().hotkey_mut();
        key.set_modifiers(HotkeyModifiers::HOTKEYF_ALT | HotkeyModifiers::HOTKEYF_CONTROL);
        key.set_key(if index == 1 { HotkeyKey::KeyK } else { HotkeyKey::KeyR });
        fs::create_dir_all(path.parent().ok_or(FAILED)?).map_err(|_| FAILED)?;
        link.create_lnk(path).map_err(|_| FAILED)
    }

    #[test]
    fn shortcut_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.lnk");
        for i in [1, 2, 0] {
            configure(&path, i).unwrap();
            assert_eq!(current(&path), Ok(i));
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod platform {
    use super::*;
    pub fn path() -> Option<PathBuf> {
        None
    }
    pub fn current(_: &Path) -> Result<i32> {
        Err(FAILED)
    }
    pub fn configure(_: &Path, _: i32) -> Result<()> {
        Err(FAILED)
    }
}
