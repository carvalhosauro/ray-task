//! Resolve as referências no cliente, antes de ocupar o banco ou enviar à janela.
use std::process::{Command, Stdio};

use serde_json::Value;

use super::Result;

fn read(repo: &str, args: &[&str]) -> Result<Option<String>> {
    let mut git = Command::new("git");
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
        .args(["--no-pager", "--no-optional-locks", "-C", repo])
        .args(args)
        .output()
        .map_err(|e| format!("Não foi possível executar o Git: {e}"))?;
    match output.status.code() {
        Some(0) => String::from_utf8(output.stdout).map(|s| Some(s.trim_end().to_owned())).map_err(|_| "Referência Git inválida.".into()),
        Some(1) => Ok(None), // HEAD destacado ou branch sem commits.
        _ => Err("Não foi possível consultar o Git. Verifique o diretório e o acesso ao repositório.".into()),
    }
}

fn pull_request(repo: &str, commit: &str) -> Option<String> {
    let refs = read(repo, &["for-each-ref", "--format=%(refname)", "--points-at", commit, "refs/pull/*/head"]).ok()??;
    let mut numbers = refs.lines().filter_map(|r| r.strip_prefix("refs/pull/")?.strip_suffix("/head")?.parse::<u64>().ok());
    let number = numbers.next()?;
    numbers.next().is_none().then(|| format!("#{number}"))
}

pub(super) fn resolve(args: &mut Value) -> Result<()> {
    let args = args.as_object_mut().unwrap();
    let Some(Value::String(repo)) = args.remove("repo") else { return Ok(()) };
    let branch = read(&repo, &["symbolic-ref", "--quiet", "HEAD"])?;
    let commit = read(&repo, &["rev-parse", "--verify", "--quiet", "HEAD"])?;
    if branch.is_none() && commit.is_none() {
        return Err("HEAD inválido no repositório Git.".into());
    }
    if let Some(branch) = branch.as_deref().and_then(|s| s.strip_prefix("refs/heads/")) {
        args.entry("branch").or_insert_with(|| branch.into());
    }
    if let Some(commit) = commit {
        if !args.contains_key("pr") && args.get("commit").is_none_or(|value| *value == commit) {
            if let Some(pr) = pull_request(&repo, &commit) {
                args.insert("pr".into(), pr.into());
            }
        }
        args.entry("commit").or_insert(Value::String(commit));
    }
    Ok(())
}
