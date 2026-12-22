//! Apenas alterações externas confirmadas, com autorização explícita nas configurações.
use std::process::{Command, Stdio};

pub(crate) fn notify(task: &ray_core::Task) {
    let summary = if task.is_done() {
        "Tarefa concluída"
    } else if task.blocked_reason.is_some() {
        "Tarefa bloqueada"
    } else {
        return;
    };
    let title: String = task.title.chars().take(160).filter(|ch| !ch.is_control()).collect();
    // Títulos vêm de clientes locais. Nunca interpolar essas strings em código.
    let spawned = std::thread::Builder::new().name("ray-task-alert".into()).spawn(move || {
        let result = command(summary, &title).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        if !matches!(result, Ok(status) if status.success()) {
            tracing::warn!("não foi possível enviar a notificação de tarefa");
        }
    });
    if let Err(error) = spawned {
        tracing::warn!(%error, "iniciar notificação");
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn command(summary: &str, title: &str) -> Command {
    let mut cmd = Command::new("notify-send");
    let body = title.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    cmd.args(["--app-name=ray-task", "--icon=ray-task", "--", summary, &body]);
    cmd
}

#[cfg(target_os = "macos")]
use macos_command as command;
#[cfg(windows)]
use windows_command as command;

#[cfg(any(test, target_os = "macos"))]
fn macos_command(summary: &str, title: &str) -> Command {
    let mut cmd = Command::new("/usr/bin/osascript");
    cmd.args(["-e", "on run argv\ndisplay notification (item 2 of argv) with title (item 1 of argv)\nend run", summary, title]);
    cmd
}

#[cfg(any(test, windows))]
fn windows_command(summary: &str, title: &str) -> Command {
    let mut cmd = Command::new("powershell.exe");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x08000000);
    cmd.env("RAY_SUMMARY", summary).env("RAY_TITLE", title).args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        r#"
        $ErrorActionPreference = 'Stop'
        Add-Type -AssemblyName System.Windows.Forms
        $icon = New-Object System.Windows.Forms.NotifyIcon
        try {
            $icon.Icon = [System.Drawing.SystemIcons]::Information
            $icon.Visible = $true
            $icon.ShowBalloonTip(4000, $env:RAY_SUMMARY, $env:RAY_TITLE, [System.Windows.Forms.ToolTipIcon]::Info)
            Start-Sleep -Seconds 5
        } finally { $icon.Dispose() }
        "#,
    ]);
    cmd
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn title_is_one_plain_text_argument_even_when_it_looks_like_an_option() {
    let cmd = command("Tarefa bloqueada", "--foo <a>& $(touch x)");
    assert_eq!(cmd.get_program(), "notify-send");
    assert_eq!(
        cmd.get_args().collect::<Vec<_>>(),
        ["--app-name=ray-task", "--icon=ray-task", "--", "Tarefa bloqueada", "--foo &lt;a&gt;&amp; $(touch x)"]
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const TITLE: &str = r#"--flag "aspas" 'ação' & $(exit 1)"#;
    const SUMMARY: &str = "Tarefa concluída";

    #[test]
    fn macos_passes_text_as_applescript_arguments() {
        let cmd = macos_command(SUMMARY, TITLE);
        assert_eq!(cmd.get_program(), "/usr/bin/osascript");
        let args: Vec<_> = cmd.get_args().collect();
        assert_eq!(args[0], "-e");
        assert!(!args[1].to_string_lossy().contains(TITLE));
        assert_eq!(&args[2..], [SUMMARY, TITLE]);
        #[cfg(target_os = "macos")]
        {
            let temp = tempfile::tempdir().unwrap();
            let status =
                Command::new("/usr/bin/osacompile").arg("-o").arg(temp.path().join("alert.scpt")).args(&args[..2]).status().unwrap();
            assert!(status.success());
        }
    }

    #[test]
    fn windows_passes_text_outside_powershell_script() {
        let cmd = windows_command(SUMMARY, TITLE);
        assert_eq!(cmd.get_program(), "powershell.exe");
        let args: Vec<_> = cmd.get_args().collect();
        assert_eq!(&args[..3], ["-NoProfile", "-NonInteractive", "-Command"]);
        assert_eq!(args.len(), 4);
        assert!(!args[3].to_string_lossy().contains(TITLE));
        for (key, value) in [("RAY_SUMMARY", SUMMARY), ("RAY_TITLE", TITLE)] {
            assert!(cmd.get_envs().any(|(name, data)| name == key && data == Some(value.as_ref())));
        }
        #[cfg(windows)]
        {
            let status = Command::new(cmd.get_program())
                .args(&args[..3])
                .env("RAY_TEST_SCRIPT", args[3])
                .arg("$ErrorActionPreference = 'Stop'; Add-Type -AssemblyName System.Windows.Forms; [void][scriptblock]::Create($env:RAY_TEST_SCRIPT)")
                .status()
                .unwrap();
            assert!(status.success());
        }
    }
}
