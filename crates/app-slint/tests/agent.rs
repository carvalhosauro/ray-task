use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use ray_core::{
    db,
    writer::{SqliteSink, Writer},
    Store, SystemClock,
};
use ray_task::{bind, controller::Controller, paths, Actions, AppWindow};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model};

fn cli(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ray-task"));
    cmd.env("RAY_TASK_DATA_DIR", dir).env_remove("RAY_TASK_AGENT").env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY").args(args);
    cmd
}

fn result(out: Output) -> Value {
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

fn run(dir: &Path, args: &[&str]) -> Value {
    result(cli(dir, args).arg("--json").output().unwrap())
}

fn git(repo: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(repo)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", repo.join("no-global-config"))
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.org", "-c", "core.hooksPath=disabled"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().trim_end().to_string()
}

#[test]
fn git_captures_the_callers_worktree_and_only_unambiguous_local_pr_refs() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let repo = dir.join("project one");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-b", "feat/auth"]);
    run(dir, &["add", "Git"]);
    let log = |cwd: &Path, flags: &[&str]| {
        result(cli(dir, &["log", "1", "Testes", "--json"]).current_dir(cwd).env("GIT_DIR", dir.join("wrong")).args(flags).output().unwrap())
    };
    let empty = log(dir, &["--repo", "project one"]);
    assert_eq!(empty["branch"], "feat/auth");
    assert!(empty["commit"].is_null());
    git(&repo, &["commit", "--allow-empty", "-m", "first"]);
    let sha = git(&repo, &["rev-parse", "HEAD"]);
    git(&repo, &["update-ref", "refs/pull/17/head", "HEAD"]);
    let nested = repo.join("src");
    std::fs::create_dir(&nested).unwrap();
    let captured = log(&nested, &["--git", "--file", "src/a.rs"]);
    assert_eq!(captured["branch"], "feat/auth");
    assert_eq!(captured["commit"], sha);
    assert_eq!(captured["pr"], "#17");
    assert_eq!(captured["files"], json!(["src/a.rs"]));
    assert!(captured.get("repo").is_none());
    let context = run(dir, &["context", "1"]);
    assert_eq!(context["events"][0]["commit"], sha);
    assert_eq!(context["events"][0]["pr"], "#17");
    assert!(!context.to_string().contains("project one"));
    let manual = log(&repo, &["--git", "--branch", "other", "--commit", "abc"]);
    assert_eq!(manual["branch"], "other");
    assert_eq!(manual["commit"], "abc");
    assert!(manual["pr"].is_null());
    assert_eq!(log(&repo, &["--git", "--pr", "#88"])["pr"], "#88");
    git(&repo, &["update-ref", "refs/pull/18/head", "HEAD"]);
    git(&repo, &["worktree", "add", "--detach", "../checkout", "HEAD"]);
    let detached = log(&dir.join("checkout"), &["--git"]);
    assert_eq!(detached["commit"], sha);
    assert!(detached["branch"].is_null());
    assert!(detached["pr"].is_null());
    let plain = log(&repo, &[]);
    assert!(plain["commit"].is_null() && plain["branch"].is_null());
}

#[test]
fn invalid_git_requests_leave_history_untouched() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["add", "Task"]);
    let before = run(dir, &["history"]);
    for args in [
        &["log", "1", "Msg", "--git"][..],
        &["log", "1", "Msg", "--repo", ""],
        &["log", "1", "Msg", "--repo", "missing"],
        &["log", "1", "Msg", "--repo", ".", "--git"],
        &["log", "1", "Msg", "--git", "--repo", "."],
        &["add", "Task", "--git"],
    ] {
        let out = cli(dir, args).current_dir(dir).env("GIT_CEILING_DIRECTORIES", dir.parent().unwrap()).output().unwrap();
        assert!(!out.status.success(), "{args:?}");
    }
    assert_eq!(run(dir, &["history"]), before);
}

#[test]
fn cli_roundtrip_ownership_and_history() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let mut conn = db::open(&dir.join("ray-task.db")).unwrap();
    let mut store = Store::new(db::load(&conn).unwrap(), Box::new(SystemClock));
    store.create_project("Backend").unwrap();
    db::apply_all(&mut conn, &store.take_ops()).unwrap();
    drop(conn);
    assert_eq!(run(dir, &["projects"])["projects"][0]["name"], "Backend");
    let created = run(dir, &["add", "Revisar integração", "--project", "backend"]);
    assert_eq!(created, run(dir, &["get", "1"]));
    assert_eq!(created["project_id"], 1);
    let start = run(dir, &["start", "1", "--agent", "a"]);
    assert_eq!(start["status"], "in_progress");
    assert_eq!(run(dir, &["list", "--project", "1", "--status", "in_progress"])["tasks"][0], start);
    assert_eq!(run(dir, &["list", "--status", "open"])["tasks"], json!([]));
    let plain = |args: &[&str]| String::from_utf8(cli(dir, args).output().unwrap().stdout).unwrap();
    assert!(plain(&["projects"]).contains("#1  Backend"));
    assert!(plain(&["get", "1"]).contains("[Backend]  @a"));
    assert!(plain(&["--help"]).contains("ray-task mcp"));
    assert!(plain(&["--version"]).contains(env!("CARGO_PKG_VERSION")));
    assert_eq!(result(cli(dir, &["--json", "add", "--", "--json"]).output().unwrap())["title"], "--json");
    run(dir, &["start", "1", "--agent", "a"]);
    for op in ["start", "complete", "release", "reopen"] {
        let out = cli(dir, &[op, "1", "--agent", "b", "--json"]).output().unwrap();
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert!(serde_json::from_slice::<Value>(&out.stderr).unwrap()["error"].is_string());
    }
    run(dir, &["release", "1", "--agent", "a"]);
    run(dir, &["start", "1", "--agent", "b"]);
    let log = cli(dir, &["log", "1", "Tudo certo", "--file", "a.rs", "--file", "b.rs", "--commit", "abc", "--json"])
        .env("RAY_TASK_AGENT", "b")
        .output()
        .unwrap();
    assert_eq!(result(log)["agent"], "b");
    assert_eq!(run(dir, &["complete", "1", "--agent", "b"])["status"], "done");
    run(dir, &["complete", "1", "--agent", "b"]);
    let history = run(dir, &["history", "1", "--limit", "10"]);
    assert_eq!(history["events"].as_array().unwrap().len(), 6);
    let event = &history["events"][1];
    assert_eq!(event["files"], json!(["a.rs", "b.rs"]));
    assert_eq!(event["commit"], "abc");
    assert_eq!(event["message"], "Tudo certo");
    assert_eq!(run(dir, &["reopen", "1"])["status"], "open");
    let human = cli(dir, &["history", "--today"]).output().unwrap();
    assert!(String::from_utf8(human.stdout).unwrap().contains("Tudo certo  abc  a.rs  b.rs"));
}

#[test]
fn invalid_cli_inputs_do_not_mutate_and_legacy_lock_prevents_migration() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let legacy = paths::acquire_lock(&dir.join("ray-task.lock")).unwrap();
    assert!(!cli(dir, &["add", "Bloqueada"]).output().unwrap().status.success());
    assert!(!dir.join("ray-task.db").exists());
    drop(legacy);
    for args in [
        &["add"][..],
        &["add", " "],
        &["add", "duas", "palavras"],
        &["add", "a", "--project", "não existe"],
        &["get", "z"],
        &["start"],
        &["get", "0"],
        &["complete", "42"],
        &["history", "--limit", "0"],
        &["log", "1"],
        &["list", "--status", "fake"],
        &["list", "--today"],
        &["projects", "--unknown", "x"],
        &["list", "--project"],
        &["history", "--today", "--today"],
        &["create-project"],
        &["update", "1", "--clear-tags", "--tag", "bug"],
        &["update", "1", "--tag", "bug", "--clear-tags"],
        &["add", "A", "--due-time", "13:00"],
        &["add", "A", "--due-date", "2027-01-02", "--due-date", "2027-01-03"],
        &["nope"],
    ] {
        let out = cli(dir, args).arg("--json").output().unwrap();
        assert!(!out.status.success(), "{args:?}");
        assert!(serde_json::from_slice::<Value>(&out.stderr).unwrap()["error"].is_string());
    }
    assert_eq!(run(dir, &["history"])["events"], json!([]));
}

#[test]
fn two_processes_can_create_but_only_one_can_claim() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let race = |a: &[&str], b: &[&str]| {
        let spawn = |args: &[&str]| cli(dir, args).arg("--json").stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let left = spawn(a);
        let right = spawn(b);
        [left.wait_with_output().unwrap(), right.wait_with_output().unwrap()]
    };
    let [a, b] = race(&["add", "um"], &["add", "dois"]);
    assert_ne!(result(a)["id"], result(b)["id"]);
    let [a, b] = race(&["start", "1", "--agent", "a"], &["start", "1", "--agent", "b"]);
    assert_ne!(a.status.success(), b.status.success());
    assert_eq!(run(dir, &["history", "1"])["events"].as_array().unwrap().len(), 2);
}

#[test]
fn mcp_session_uses_stdio_and_shares_state_with_cli() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-b", "feat/session"]);
    let mut mcp = cli(dir.path(), &["mcp"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = mcp.stdin.take().unwrap();
    writeln!(input, "invalid").unwrap();
    for msg in [
        json!({"id":0,"method":"tools/list"}),
        json!({"id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"agent-a","version":"1"}}}),
        json!({"method":"notifications/initialized"}),
        json!({"id":2,"method":"tools/list"}),
        json!({"id":"add","method":"tools/call","params":{"name":"ray_task_add","arguments":{"title":"Via MCP"}}}),
        json!({"id":4,"method":"tools/call","params":{"name":"ray_task_start","arguments":{"id":1}}}),
        json!({"id":5,"method":"tools/call","params":{"name":"ray_task_log","arguments":{"id":1,"message":"ok","files":[false]}}}),
        json!({"id":6,"method":"tools/call","params":{"name":"ray_task_fake"}}),
        json!({"id":7,"method":"ping"}),
        json!({"id":8,"method":"tools/call","params":{"name":"ray_task_log","arguments":{"id":1,"message":"Pronto","branch":"feat/auth","pr":"#53","commit":"f910"}}}),
        json!({"id":9,"method":"tools/call","params":{"name":"ray_task_block","arguments":{"id":1,"reason":"Falta revisão"}}}),
        json!({"id":10,"method":"tools/call","params":{"name":"ray_task_context","arguments":{"id":1,"limit":2}}}),
        json!({"id":11,"method":"tools/call","params":{"name":"ray_task_unblock","arguments":{"id":1}}}),
        json!({"id":12,"method":"tools/call","params":{"name":"ray_task_log","arguments":{"id":1,"message":"Relative","repo":"."}}}),
        json!({"id":13,"method":"tools/call","params":{"name":"ray_task_log","arguments":{"id":1,"message":"Session","repo":dir.path()}}}),
    ] {
        let mut msg = msg;
        msg["jsonrpc"] = json!("2.0");
        writeln!(input, "{msg}").unwrap();
    }
    drop(input);
    let out = mcp.wait_with_output().unwrap();
    assert!(out.status.success());
    let rows: Vec<Value> = String::from_utf8(out.stdout).unwrap().lines().map(|s| serde_json::from_str(s).unwrap()).collect();
    assert_eq!(rows.len(), 15);
    assert_eq!(rows[0]["error"]["code"], -32700);
    assert_eq!(rows[1]["error"]["code"], -32600);
    assert_eq!(rows[2]["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(rows[3]["result"]["tools"].as_array().unwrap().len(), 15);
    let log = rows[3]["result"]["tools"].as_array().unwrap().iter().find(|t| t["name"] == "ray_task_log").unwrap();
    assert_eq!(log["inputSchema"]["properties"]["repo"]["type"], "string");
    assert_eq!(rows[13]["result"]["isError"], true);
    assert_eq!(rows[14]["result"]["structuredContent"]["branch"], "feat/session");
    assert_eq!(rows[4]["id"], "add");
    assert_eq!(rows[4]["result"]["structuredContent"]["id"], 1);
    assert_eq!(rows[5]["result"]["structuredContent"]["claimed_by"], "agent-a");
    assert_eq!(rows[6]["result"]["isError"], true);
    assert_eq!(rows[7]["error"]["code"], -32602);
    assert_eq!(rows[8]["result"], json!({}));
    let context = &rows[11]["result"]["structuredContent"];
    assert_eq!(context["task"]["status"], "blocked");
    assert_eq!(context["events"].as_array().unwrap().len(), 2);
    assert_eq!(context["events"][0]["message"], "Falta revisão");
    assert_eq!(context["events"][1]["branch"], "feat/auth");
    assert_eq!(context["events"][1]["pr"], "#53");
    assert_eq!(rows[12]["result"]["structuredContent"]["status"], "in_progress");
    assert_eq!(run(dir.path(), &["get", "1"])["claimed_by"], "agent-a");
}

fn wsl_call(mut cmd: Command, tool: &str, args: Value) -> std::process::Child {
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    for msg in [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","clientInfo":{"name":"fallback"}}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":tool,"arguments":args}}),
    ] {
        writeln!(input, "{msg}").unwrap();
    }
    child
}

fn wsl_result(child: std::process::Child) -> Value {
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let rows: Vec<Value> = String::from_utf8(out.stdout).unwrap().lines().map(|s| serde_json::from_str(s).unwrap()).collect();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1]["id"], 2);
    rows[1]["result"].clone()
}

#[test]
fn wsl_clients_share_tasks_and_keep_separate_identities() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let call = |agent, tool, args| {
        let mut cmd = cli(dir, &["mcp", "--agent", agent, "--wsl", "Ubuntu-24.04"]);
        cmd.env("RAY_TASK_AGENT", "ignored");
        wsl_result(wsl_call(cmd, tool, args))
    };
    let added = call("codex", "ray_task_add", json!({"title":"Revisão do código"}));
    assert_eq!(added["structuredContent"]["id"], 1);
    assert_eq!(call("codex", "ray_task_start", json!({"id":1}))["structuredContent"]["claimed_by"], "codex");
    assert_eq!(call("claude-code", "ray_task_complete", json!({"id":1}))["isError"], true);
    assert_eq!(call("claude-code", "ray_task_get", json!({"id":1}))["structuredContent"]["title"], "Revisão do código");
    assert_eq!(call("codex", "ray_task_log", json!({"id":1,"message":"Pronto"}))["isError"], false);
    for repo in [".", "C:/app", "//server/share"] {
        assert_eq!(call("codex", "ray_task_log", json!({"id":1,"message":"Inválido","repo":repo}))["isError"], true);
    }
    let events = run(dir, &["history", "1"]);
    assert_eq!(events["events"].as_array().unwrap().len(), 3);
    assert_eq!(events["events"][0]["agent"], "codex");
    assert_eq!(events["events"][0]["message"], "Pronto");
}

#[test]
fn invalid_mcp_settings_fail_before_opening_the_database() {
    let temp = tempfile::tempdir().unwrap();
    for flags in [
        &["--wsl"][..],
        &["--wsl", ""],
        &["--wsl", "--exec"],
        &["--wsl", "Ubuntu", "--wsl", "Debian"],
        &["--agent", " "],
        &["--agent", "a", "--agent", "b"],
        &["--unknown", "x"],
    ] {
        let out = cli(temp.path(), &["mcp"]).args(flags).output().unwrap();
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8(out.stderr).unwrap().contains("Uso: ray-task mcp"));
    }
    assert!(!temp.path().join("ray-task.db").exists());
}

#[cfg(unix)]
#[test]
fn wsl_git_uses_the_selected_distribution_and_literal_linux_paths() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let repo = dir.join("código $(exit 1)");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-b", "feat/wsl"]);
    git(&repo, &["commit", "--allow-empty", "-m", "start"]);
    git(&repo, &["update-ref", "refs/pull/9/head", "HEAD"]);
    let exe = dir.join("wsl.exe");
    std::fs::write(
        &exe,
        r#"#!/bin/sh
set -eu
[ "$1" = "--distribution" ] && [ "$2" = "Minha Distro" ] && [ "$3" = "--exec" ] || exit 2
shift 3
export GIT_DIR=/invalid
exec "$@"
"#,
    )
    .unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).unwrap();
    run(dir, &["add", "test"]);
    let log = || {
        let mut cmd = cli(dir, &["mcp", "--wsl", "Minha Distro", "--agent", "claude-code"]);
        cmd.env("PATH", format!("{}:{}", dir.display(), std::env::var("PATH").unwrap()));
        wsl_result(wsl_call(cmd, "ray_task_log", json!({"id":1,"message":"Capturado","repo":repo})))
    };
    let entry = &log()["structuredContent"];
    assert_eq!(entry["branch"], "feat/wsl");
    assert_eq!(entry["commit"], git(&repo, &["rev-parse", "HEAD"]));
    assert_eq!(entry["pr"], "#9");
    assert_eq!(entry["agent"], "claude-code");
    std::fs::write(&exe, "#!/bin/sh\nexit 2\n").unwrap();
    assert_eq!(log()["isError"], true);
    let history = run(dir, &["history", "1"]);
    assert_eq!(history["events"].as_array().unwrap().len(), 2);
    assert_eq!(history["events"][0]["branch"], "feat/wsl");
    assert!(!history.to_string().contains("$(exit 1)"));
}

#[test]
fn running_desktop_observes_claims_and_keeps_its_own_edits() {
    i_slint_backend_testing::init_no_event_loop();
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ray-task.db");
    let _owner = paths::acquire_lock(&db.with_extension("owner")).unwrap();
    let conn = db::open(&db).unwrap();
    let store = Store::new(db::load(&conn).unwrap(), Box::new(SystemClock));
    let writer = Writer::spawn(SqliteSink(conn), |_| {});
    let handle = writer.handle();
    let ui = AppWindow::new().unwrap();
    let mut binding = bind::bind(&ui, Controller::new(store, Box::new(move |ops| handle.send(ops))), Box::new(|| {}));
    binding.start_agent_commands(&db, writer.handle());
    let actions = ui.global::<Actions>();
    actions.invoke_select_nav(2);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(100));
    let live = |args: &[&str]| {
        let mut child = cli(dir.path(), args).arg("--json").stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        while child.try_wait().unwrap().is_none() {
            i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(45));
            std::thread::sleep(Duration::from_millis(2));
        }
        child.wait_with_output().unwrap()
    };
    actions.invoke_commit_new("Local".into());
    let mut child = cli(dir.path(), &["--palette"]).spawn().unwrap();
    while child.try_wait().unwrap().is_none() {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(45));
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(child.wait().unwrap().success());
    let launcher = ui.global::<ray_task::Launcher>();
    assert!(launcher.get_visible() && launcher.get_compact());
    launcher.invoke_dismiss();
    let cmd = cli(dir.path(), &["mcp", "--wsl", "Ubuntu", "--agent", "codex"]);
    let mut child = wsl_call(cmd, "ray_task_start", json!({"id":1}));
    while child.try_wait().unwrap().is_none() {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(45));
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(wsl_result(child)["isError"], false);
    assert!(ui.get_tasks().row_data(0).unwrap().meta.contains("Codex"));
    assert!(!live(&["start", "1", "--agent", "other"]).status.success());
    actions.invoke_move_selection(1);
    assert!(actions.invoke_key("h".into(), true, false, false, false));
    assert_eq!(actions.get_activity_id(), 1);
    assert_eq!(actions.get_activity_rows().row_count(), 2);
    git(dir.path(), &["init", "-b", "feat/ui"]);
    result(live(&[
        "log",
        "1",
        "Validando",
        "--agent",
        "codex",
        "--repo",
        dir.path().to_str().unwrap(),
        "--pr",
        "#5",
        "--commit",
        "abc",
        "--file",
        "ui.rs",
    ]));
    assert_eq!(ui.get_tasks().row_data(0).unwrap().progress, "Validando");
    let event = actions.get_activity_rows().row_data(0).unwrap();
    assert_eq!(event.label, "Progresso · Codex");
    assert_eq!(event.detail, "Validando");
    assert!(
        event.refs.contains("Branch feat/ui")
            && event.refs.contains("PR #5")
            && event.refs.contains("Commit abc")
            && event.refs.contains("ui.rs")
    );
    result(live(&["block", "1", "Preciso de revisão", "--agent", "codex"]));
    assert_eq!(ui.get_tasks().row_data(0).unwrap().progress, "Preciso de revisão");
    assert!(ui.get_tasks().row_data(0).unwrap().blocked);
    assert!(actions.get_activity_rows().row_data(0).unwrap().alert);
    assert!(!live(&["unblock", "1", "--agent", "other"]).status.success());
    assert_eq!(run(dir.path(), &["list", "--status", "blocked"])["tasks"][0]["id"], 1);
    assert_eq!(run(dir.path(), &["context", "1", "--limit", "1"])["events"][0]["kind"], "blocked");
    let plain = cli(dir.path(), &["context", "1"]).output().unwrap();
    assert!(String::from_utf8(plain.stdout).unwrap().contains("feat/ui"));
    result(live(&["unblock", "1", "--agent", "codex"]));
    assert_eq!(ui.get_tasks().row_data(0).unwrap().progress, "Validando");
    actions.invoke_show_activity(0);
    actions.invoke_key(slint::platform::Key::Delete.into(), false, false, false, false);
    assert_eq!(ui.get_tasks().row_count(), 1);
    result(live(&["add", "Remota"]));
    assert_eq!(ui.get_tasks().row_count(), 2);
    actions.invoke_commit_new("Outra".into());
    result(live(&["complete", "1", "--agent", "codex"]));
    assert_eq!(ui.get_tasks().row_count(), 2);
    assert!(actions.get_activity_rows().row_data(0).unwrap().done);
    actions.invoke_key(slint::platform::Key::DownArrow.into(), false, false, false, false);
    assert!(actions.get_activity_scroll() > 0);
    actions.invoke_key(slint::platform::Key::UpArrow.into(), false, false, false, false);
    assert!(actions.get_activity_scroll() < 0);
    actions.invoke_key(slint::platform::Key::Escape.into(), false, false, false, false);
    assert_eq!(actions.get_activity_id(), -1);
    assert_eq!(actions.get_activity_rows().row_count(), 0);
    let list = run(dir.path(), &["list"]);
    assert_eq!(list["tasks"][0]["status"], "done");
    assert_eq!(list["tasks"][1]["title"], "Remota");
    assert_eq!(list["tasks"][2]["title"], "Outra");
    result(live(&["create-project", "Equipe"]));
    assert_eq!(ui.get_nav().row_data(3).unwrap().label, "Equipe");
    let task = result(live(&[
        "add",
        "Corrigir",
        "--project",
        "Equipe",
        "--tag",
        "API",
        "--tag",
        "QA",
        "--due-date",
        "2028-01-01",
        "--due-time",
        "10:00",
    ]));
    let id = task["id"].as_i64().unwrap();
    let edit = result(live(&["update", &id.to_string(), "--title", "Ajustar", "--notes", "Rever", "--due-date", "", "--tag", "Teste"]));
    assert!(edit["due_date"].is_null() && edit["due_time"].is_null());
    {
        let ctrl = binding.controller();
        let task = ctrl.store.task(id).unwrap();
        assert_eq!(task.notes, "Rever");
        assert_eq!(task.title, "Ajustar");
        assert_eq!(ctrl.store.tag(task.tags[0]).unwrap().name, "Teste");
    }
    result(live(&["update", &id.to_string(), "--clear-tags"]));
    assert!(binding.controller().store.task(id).unwrap().tags.is_empty());
    actions.invoke_new_project();
    actions.invoke_prompt_accept("Local".into());
    assert_eq!(binding.controller().store.project(2).unwrap().name, "Local");
    assert_eq!(writer.shutdown(Duration::from_secs(2)), Some(0));
    actions.invoke_show_activity(0);
    assert!(!actions.get_activity_error().is_empty());
    assert_eq!(actions.get_activity_rows().row_count(), 0);
}

#[cfg(unix)]
#[test]
fn local_notification_wakes_the_listener_and_cleans_up_on_drop() {
    use std::os::unix::net::UnixDatagram;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ray-task.db");
    let socket = path.with_extension("notify");
    let (tx, rx) = std::sync::mpsc::channel();
    let listener = ray_task::agent::Listener::start(&path, move || tx.send(()).is_ok()).unwrap();
    UnixDatagram::unbound().unwrap().send_to(&[1], &socket).unwrap();
    rx.recv_timeout(Duration::from_secs(2)).unwrap();
    drop(listener);
    assert!(!socket.exists());
}

#[cfg(target_os = "linux")]
#[test]
fn cli_follows_the_desktop_xdg_database_and_runtime_lock() {
    let dir = tempfile::tempdir().unwrap();
    let mut cmd = cli(dir.path(), &["projects", "--json"]);
    cmd.env_remove("RAY_TASK_DATA_DIR")
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .env("XDG_STATE_HOME", dir.path().join("state"))
        .env("XDG_RUNTIME_DIR", dir.path().join("run"));
    assert_eq!(result(cmd.output().unwrap())["projects"], json!([]));
    let profile = if cfg!(feature = "preview") { "ray-task-preview" } else { "ray-task" };
    assert!(dir.path().join("data").join(profile).join("ray-task.db").exists());
    assert!(dir.path().join("run").join(format!("{profile}.lock")).exists());
    if cfg!(feature = "preview") {
        assert!(!dir.path().join("data/ray-task").exists());
        assert!(!dir.path().join("run/ray-task.lock").exists());
    }
}

#[test]
fn agent_changes_preserve_desktop_notes_due_time_and_tags() {
    use ray_core::{Due, View};
    let dir = tempfile::tempdir().unwrap();
    let mut conn = db::open(&dir.path().join("ray-task.db")).unwrap();
    let mut store = Store::new(db::load(&conn).unwrap(), Box::new(SystemClock));
    let project = store.create_project("Testes").unwrap();
    let tag = store.ensure_tag(project, "cli").unwrap();
    let task = store.create_task(View::Project(project), "Contrato").unwrap();
    store.update_text(task, "Contrato", "Revisar notas").unwrap();
    store.add_tag(task, tag).unwrap();
    store.set_due(task, Some(Due { date: "2027-01-01".parse().unwrap(), time: Some("16:30".parse().unwrap()) })).unwrap();
    db::apply_all(&mut conn, &store.take_ops()).unwrap();
    drop(conn);
    let dir = dir.path();
    run(dir, &["start", "1"]);
    let row = run(dir, &["complete", "1"]);
    assert_eq!(row["tag_ids"], json!([tag]));
    assert_eq!(row["due_time"], "16:30");
    assert_eq!(row["notes"], "Revisar notas");
    let get = cli(dir, &["get", "1"]).output().unwrap();
    let plain = String::from_utf8(get.stdout).unwrap();
    assert!(plain.contains("2027-01-01 16:30"));
    assert!(plain.contains("Revisar notas"));
}

#[test]
fn mcp_handles_bad_envelopes_and_negotiates_a_supported_version() {
    let dir = tempfile::tempdir().unwrap();
    let mut mcp = cli(dir.path(), &["mcp"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    mcp.stdin
        .take()
        .unwrap()
        .write_all(
            br#"{"jsonrpc":"2.0","method":"ping","id":false}
{"jsonrpc":"2.0","method":"initialize","id":1,"params":{}}
{"jsonrpc":"2.0","method":"initialize","id":2,"params":{"protocolVersion":"unknown"}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","method":"unknown","id":3}
{"jsonrpc":"2.0","method":"tools/call","id":4,"params":{"name":"ray_task_list"}}
"#,
        )
        .unwrap();
    let out = mcp.wait_with_output().unwrap();
    let rows: Vec<Value> = String::from_utf8(out.stdout).unwrap().lines().map(|s| serde_json::from_str(s).unwrap()).collect();
    assert_eq!(rows[0]["error"]["code"], -32600);
    assert_eq!(rows[1]["error"]["code"], -32602);
    assert_eq!(rows[2]["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(rows[3]["error"]["code"], -32601);
    assert_eq!(rows[4]["result"]["structuredContent"]["tasks"], json!([]));
}

/// Isola o PATH no processo filho para nunca enviar notificações ao desktop de quem roda os testes.
#[cfg(target_os = "linux")]
#[test]
fn linux_notifications_only_for_confirmed_agent_transitions() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let Ok(output) = std::env::var("RAY_TEST_ALERT_LOG") else {
        let helper = dir.path().join("notify-send");
        fs::write(
            &helper,
            r#"#!/bin/sh
printf '%s|%s\n' "$4" "$5" >> "$RAY_TEST_ALERT_LOG"
"#,
        )
        .unwrap();
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
        let alerts = dir.path().join("alerts");
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "linux_notifications_only_for_confirmed_agent_transitions"])
            .env("PATH", dir.path())
            .env("RAY_TEST_ALERT_LOG", &alerts)
            .status()
            .unwrap();
        assert!(child.success());
        let messages = fs::read_to_string(alerts).unwrap();
        assert_eq!(messages.lines().count(), 2);
        assert!(messages.contains("Tarefa bloqueada|A &amp; B"));
        assert!(messages.contains("Tarefa concluída|A &amp; B"));
        return;
    };
    i_slint_backend_testing::init_no_event_loop();
    let db = dir.path().join("ray-task.db");
    let conn = db::open(&db).unwrap();
    let store = Store::new(db::load(&conn).unwrap(), Box::new(SystemClock));
    let writer = Writer::spawn(SqliteSink(conn), |_| {});
    let handle = writer.handle();
    let ui = AppWindow::new().unwrap();
    let mut binding = bind::bind(&ui, Controller::new(store, Box::new(move |ops| handle.send(ops))), Box::new(|| {}));
    binding.start_agent_commands(&db, writer.handle());
    let actions = ui.global::<Actions>();
    actions.invoke_set_agent_notifications(true);
    actions.invoke_commit_new("A & B".into());
    let send = |op: &str, args: Value| {
        let request = json!({"deadline":u64::MAX, "op":op, "args":args, "token":"test"});
        fs::write(db.with_extension("request"), request.to_string()).unwrap();
        actions.invoke_agent_request();
        let response: Value = serde_json::from_slice(&fs::read(db.with_extension("response")).unwrap()).unwrap();
        assert!(response.get("error").is_none(), "{response}");
    };
    let wait_for = |count| {
        for _ in 0..200 {
            if fs::read_to_string(&output).unwrap_or_default().lines().count() == count {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("faltou notificação {count}");
    };
    send("start", json!({"id":1,"agent":"a"}));
    for _ in 0..2 {
        send("block", json!({"id":1,"agent":"a","reason":"revisão"}));
    }
    wait_for(1);
    send("unblock", json!({"id":1,"agent":"a"}));
    send("complete", json!({"id":1,"agent":"a"}));
    wait_for(2);
    assert_eq!(writer.shutdown(Duration::from_secs(2)), Some(0));
}

#[test]
fn mcp_task_details_are_atomic_and_owned() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let call = |tool: &str, args| {
        wsl_result(wsl_call(cli(dir, &["mcp", "--agent", "codex", "--wsl", "Ubuntu"]), &format!("ray_task_{tool}"), args))
    };
    let ok = |tool, args| {
        let result = call(tool, args);
        assert_eq!(result["isError"], false, "{result}");
        result["structuredContent"].clone()
    };
    let project = ok("create_project", json!({"name":"  Loja  "}));
    assert_eq!(project["name"], "Loja");
    assert_eq!(ok("create_project", json!({"name":"loja"})), project);
    assert_eq!(ok("projects", json!({}))["projects"], json!([project]));
    let task = ok(
        "add",
        json!({"title":"Vendas","notes":"Conferir","due_date":"2028-02-29","due_time":"09:05",
        "project":"Loja","tags":["bug","API","api"]}),
    );
    assert_eq!(task["tags"], json!(["bug", "API"]));
    assert_eq!(task["tag_ids"], json!([1, 2]));
    assert_eq!(task["due_time"], "09:05");
    assert_eq!(task, ok("get", json!({"id":1})));
    assert_eq!(ok("history", json!({"id":1}))["events"].as_array().unwrap().len(), 1);
    ok("create_project", json!({"name":"Outro"}));
    ok("add", json!({"title":"Em outro projeto","project":"Outro","tags":["QA"]}));
    for args in [
        json!({"id":1}),
        json!({"id":1,"notes":null}),
        json!({"id":1,"tags":[""]}),
        json!({"id":1,"notes":"Não salvar","due_date":"2027-02-29"}),
        json!({"id":1,"due_time":"24:00"}),
        json!({"id":1,"due_time":"08:00","due_date":null}),
        json!({"id":1,"tags":[],"tag_ids":[]}),
        json!({"id":1,"tag_ids":[3],"title":"Não salvar"}),
        json!({"id":1,"tag_ids":[999]}),
        json!({"id":1,"tag_ids":[0]}),
        json!({"id":1,"title":" "}),
    ] {
        assert_eq!(call("update", args.clone())["isError"], true, "{args}");
    }
    assert_eq!(call("add", json!({"title":"Sem projeto","tags":["QA"]}))["isError"], true);
    assert_eq!(ok("get", json!({"id":1})), task);
    let edit = ok("update", json!({"id":1,"tag_ids":[2,2]}));
    assert_eq!(edit["tags"], json!(["API"]));
    assert_eq!(edit["notes"], "Conferir");
    assert_eq!(edit["due_date"], "2028-02-29");
    assert_eq!(edit, ok("update", json!({"id":1,"tags":["api"]})));
    let history = ok("history", json!({"id":1}));
    assert_eq!(history["events"].as_array().unwrap().len(), 2);
    assert_eq!(history["events"][0]["kind"], "updated");
    assert_eq!(history["events"][0]["agent"], "codex");
    ok("start", json!({"id":1}));
    assert_eq!(call("update", json!({"id":1,"agent":"claude-code","notes":"Não salvar"}))["isError"], true);
    let edit = ok("update", json!({"id":1,"title":"Revisar","notes":"","due_time":null,"tags":[]}));
    assert_eq!(edit["title"], "Revisar");
    assert_eq!(edit["notes"], "");
    assert!(edit["due_time"].is_null());
    assert_eq!(edit["due_date"], "2028-02-29");
    assert_eq!(edit["tags"], json!([]));
    let event = ok("log", json!({"id":1,"message":"Pronto","files":["vendas.rs"]}));
    assert!(event["id"].is_number() && event["at"].is_string());
    assert_eq!(event, ok("history", json!({"id":1}))["events"][0]);
    let done = ok("complete", json!({"id":1}));
    assert_eq!(done["completed_by"], "codex");
    assert!(done["claimed_by"].is_null() && done["latest_progress"].is_null());
    assert_eq!(ok("complete", json!({"id":1,"agent":"claude-code"})), done);
    assert_eq!(ok("list", json!({"status":"done","project":"Loja"}))["tasks"], json!([done]));
    assert_eq!(ok("context", json!({"id":1}))["task"], done);
    assert!(ok("reopen", json!({"id":1}))["completed_by"].is_null());
    assert_eq!(ok("complete", json!({"id":1,"agent":"claude-code"}))["completed_by"], "claude-code");
    assert_eq!(run(dir, &["get", "1"])["completed_by"], "claude-code");
    assert!(String::from_utf8(cli(dir, &["get", "1"]).output().unwrap().stdout).unwrap().contains("@claude-code"));
}

#[test]
fn simultaneous_mcp_claims_have_one_winner_and_one_started_event() {
    use std::io::{BufRead, BufReader};
    use std::sync::Barrier;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let barrier = Barrier::new(2);
    let client = |name: &str| {
        let mut child =
            cli(dir, &["mcp", "--agent", name, "--wsl", "Ubuntu-24.04"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        writeln!(input, "{}", json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}})).unwrap();
        assert!(lines.next().unwrap().unwrap().contains("serverInfo"));
        writeln!(input, "{}", json!({"jsonrpc":"2.0","method":"notifications/initialized"})).unwrap();
        (child, input, lines)
    };
    let mut codex = client("codex");
    let mut claude = client("claude-code");
    for _ in 0..20 {
        let id = run(dir, &["add", "Disputa"])["id"].as_i64().unwrap();
        let request = json!({"jsonrpc":"2.0","id":id+1,"method":"tools/call","params":{"name":"ray_task_start","arguments":{"id":id}}});
        std::thread::scope(|scope| {
            let first = scope.spawn(|| {
                barrier.wait();
                writeln!(codex.1, "{request}").unwrap();
            });
            barrier.wait();
            writeln!(claude.1, "{request}").unwrap();
            first.join().unwrap();
        });
        let a: Value = serde_json::from_str(&codex.2.next().unwrap().unwrap()).unwrap();
        let b: Value = serde_json::from_str(&claude.2.next().unwrap().unwrap()).unwrap();
        let (winner, ok, denied) = if a["result"]["isError"] == false { ("codex", a, b) } else { ("claude-code", b, a) };
        assert_eq!(ok["result"]["structuredContent"]["claimed_by"], winner);
        assert_eq!(denied["result"]["isError"], true);
        assert!(denied["result"]["content"][0]["text"].as_str().unwrap().contains(&format!("em andamento com {winner}")));
        let context = run(dir, &["context", &id.to_string()]);
        assert_eq!(context["task"]["claimed_by"], winner);
        assert_eq!(context["events"].as_array().unwrap().len(), 2);
        assert_eq!(context["events"][0]["kind"], "started");
        assert_eq!(context["events"][0]["agent"], winner);
    }
    for (mut child, input, _) in [codex, claude] {
        drop(input);
        assert!(child.wait().unwrap().success());
    }
}
