//! Resolve as referências no cliente, antes de ocupar o banco ou enviar à janela.
use std::process::{Command, Stdio};

use serde_json::Value;

use super::Result;

struct Repo<'a> {
    path: &'a str,
    wsl: Option<&'a str>,
}

impl Repo<'_> {
    fn command(&self) -> Result<Command> {
        let Some(distro) = self.wsl else {
            if !std::path::Path::new(self.path).is_absolute() {
                return Err("Informe o caminho absoluto do repositório.".into());
            }
            return Ok(Command::new("git"));
        };
        if !self.path.starts_with('/') || self.path.starts_with("//") {
            return Err("Informe o caminho absoluto no WSL, por exemplo /home/user/repo.".into());
        }
        // Só a configuração do servidor escolhe a distribuição. --exec dispensa o shell.
        #[cfg(windows)]
        let mut cmd = {
            let root = std::env::var_os("SystemRoot").ok_or("SystemRoot não encontrado.")?;
            Command::new(std::path::PathBuf::from(root).join(r"System32\wsl.exe"))
        };
        #[cfg(not(windows))]
        let mut cmd = Command::new("wsl.exe");
        cmd.args([
            "--distribution",
            distro,
            "--exec",
            "/usr/bin/env",
            "-u",
            "GIT_DIR",
            "-u",
            "GIT_WORK_TREE",
            "-u",
            "GIT_COMMON_DIR",
            "GIT_NO_LAZY_FETCH=1",
            "GIT_ALLOW_PROTOCOL=",
            "GIT_TERMINAL_PROMPT=0",
            "git",
        ]);
        Ok(cmd)
    }

    fn read(&self, args: &[&str]) -> Result<Option<String>> {
        let mut git = self.command()?;
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut git, 0x08000000);

        let output = git
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_COMMON_DIR")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null())
            .args(["--no-pager", "--no-optional-locks", "-C", self.path])
            .args(args)
            .output()
            .map_err(|e| format!("Não foi possível executar o Git: {e}"))?;
        match output.status.code() {
            Some(0) => {
                String::from_utf8(output.stdout).map(|s| Some(s.trim_end().to_owned())).map_err(|_| "Referência Git inválida.".into())
            }
            Some(1) => Ok(None), // HEAD destacado ou branch sem commits.
            _ => Err("Não foi possível consultar o Git. Verifique o diretório e o acesso ao repositório.".into()),
        }
    }

    fn pull_request(&self, commit: &str) -> Option<String> {
        let refs = self.read(&["for-each-ref", "--format=%(refname)", "--points-at", commit, "refs/pull/*/head"]).ok()??;
        let mut numbers = refs.lines().filter_map(|r| r.strip_prefix("refs/pull/")?.strip_suffix("/head")?.parse::<u64>().ok());
        let number = numbers.next()?;
        numbers.next().is_none().then(|| format!("#{number}"))
    }
}

pub(super) fn resolve(args: &mut Value, wsl: Option<&str>) -> Result<()> {
    let args = args.as_object_mut().unwrap();
    let Some(Value::String(path)) = args.remove("repo") else { return Ok(()) };
    let repo = Repo { path: &path, wsl };
    let branch = repo.read(&["symbolic-ref", "--quiet", "HEAD"])?;
    let commit = repo.read(&["rev-parse", "--verify", "--quiet", "HEAD"])?;
    if branch.is_none() && commit.is_none() {
        return Err("HEAD inválido no repositório Git.".into());
    }
    if let Some(branch) = branch.as_deref().and_then(|s| s.strip_prefix("refs/heads/")) {
        args.entry("branch").or_insert_with(|| branch.into());
    }
    if let Some(commit) = commit {
        if !args.contains_key("pr") && args.get("commit").is_none_or(|value| *value == commit) {
            if let Some(pr) = repo.pull_request(&commit) {
                args.insert("pr".into(), pr.into());
            }
        }
        args.entry("commit").or_insert(Value::String(commit));
    }
    Ok(())
}
