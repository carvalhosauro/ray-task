//! Comandos compartilhados entre a CLI, o servidor MCP e a janela em execução.
mod cli;
mod git;
mod ipc;
mod mcp;

use ray_core::{db, DomainError, Project, Store, SystemClock, Task, View};
use serde_json::{json, Value};

pub use cli::run;
pub use ipc::request_palette;
pub(crate) use ipc::Inbox;
#[cfg(unix)]
pub use ipc::Listener;

type Result<T> = std::result::Result<T, String>;
pub(crate) enum Change {
    Palette,
    Task(Task),
    Progress(i64, String),
}

type Reply = (Value, Option<Change>);

const MUTATIONS: &[&str] = &["add", "start", "release", "block", "unblock", "complete", "reopen", "log"];

fn project_id(projects: &[Project], name: &str) -> Result<i64> {
    if let Ok(id) = name.parse::<i64>() {
        if projects.iter().any(|p| p.id == id) {
            return Ok(id);
        }
    }
    let mut matches = projects.iter().filter(|p| p.name.to_lowercase() == name.to_lowercase());
    let project = matches.next().ok_or_else(|| format!("Projeto '{name}' não existe. Consulte ray-task projects."))?;
    if matches.next().is_some() {
        return Err("Nome ambíguo. Use o ID do projeto.".into());
    }
    Ok(project.id)
}

fn status(task: &Task) -> &'static str {
    if task.is_done() {
        "done"
    } else if task.blocked_reason.is_some() {
        "blocked"
    } else if task.claimed_by.is_some() {
        "in_progress"
    } else {
        "open"
    }
}

fn task_json(task: &Task, projects: &[Project]) -> Value {
    let project = task.project_id.and_then(|id| projects.iter().find(|p| p.id == id));
    json!({
        "id":task.id,"title":task.title,"notes":task.notes,"status":status(task),
        "project":project.map(|p| &p.name),"project_id":task.project_id,"claimed_by":task.claimed_by,
        "blocked_reason":task.blocked_reason,"latest_progress":task.latest_progress,
        "created_at":db::fmt_utc(&task.created_at),"updated_at":db::fmt_utc(&task.updated_at),
        "completed_at":task.completed_at.as_ref().map(db::fmt_utc),
        "due_date":task.due.map(|d| d.date.to_string()),"due_time":task.due.and_then(|d| d.time).map(|t|t.format("%H:%M").to_string()),
        "tag_ids":task.tags
    })
}

fn execute(conn: &mut db::Connection, op: &str, args: &Value) -> Result<Reply> {
    validate(op, args)?;
    let id = args["id"].as_i64();
    let events = |default| -> Result<Vec<Value>> {
        let limit = args["limit"].as_i64().unwrap_or(default);
        Ok(db::history(conn, id, args["today"].as_bool().unwrap_or(false), limit)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|e| {
                json!({
                    "id":e.id,"task_id":e.task_id,"title":e.title,"kind":e.kind,"agent":e.agent,
                    "at":e.at,"message":e.message,"commit":e.commit,"branch":e.branch,"pr":e.pr,
                    "files":serde_json::from_str::<Value>(&e.files_json).unwrap_or_default()
                })
            })
            .collect())
    };
    if op == "history" {
        return Ok((json!({"events":events(100)?}), None));
    }
    let snapshot = if op == "list" { db::load(conn) } else { db::load_for_command(conn, id) }.map_err(|e| e.to_string())?;
    let projects = &snapshot.projects;
    let project = args["project"].as_str().map(|name| project_id(projects, name)).transpose()?;
    if op == "projects" {
        let rows: Vec<_> = projects.iter().map(|p| json!({"id":p.id,"name":p.name})).collect();
        return Ok((json!({"projects":rows}), None));
    }
    if op == "list" {
        let filter = args["status"].as_str().unwrap_or("all");
        let rows: Vec<_> = snapshot
            .tasks
            .iter()
            .filter(|t| project.is_none() || t.project_id == project)
            .filter(|t| filter == "all" || status(t) == filter)
            .map(|task| task_json(task, projects))
            .collect();
        return Ok((json!({"tasks":rows}), None));
    }
    let agent = args["agent"].as_str().unwrap_or("cli");
    if let Some(id) = id {
        let task = snapshot.tasks.iter().find(|t| t.id == id).ok_or_else(|| DomainError::TaskNotFound(id).to_string())?;
        if op == "context" {
            return Ok((json!({"task": task_json(task, projects), "events": events(20)?}), None));
        }
        if op == "get" {
            return Ok((task_json(task, projects), None));
        }
        if let Some(owner) = &task.claimed_by {
            if owner != agent {
                return Err(DomainError::Claimed(id, owner.clone()).to_string());
            }
        }
        if op == "log" {
            let files = args.get("files").cloned().unwrap_or_else(|| json!([]));
            let message = args["message"].as_str().unwrap();
            let refs = db::GitRefs { commit: args["commit"].as_str(), branch: args["branch"].as_str(), pr: args["pr"].as_str() };
            db::log_progress_with_refs(conn, id, agent, message, refs, &files.to_string()).map_err(|e| e.to_string())?;
            return Ok((
                json!({"task_id":id,"agent":agent,"message":message,"kind":"progress",
                    "branch":args["branch"],"commit":args["commit"],"pr":args["pr"],"files":files}),
                Some(Change::Progress(id, message.into())),
            ));
        }
    }
    let mut store = Store::new(snapshot, Box::new(SystemClock));
    let id = match op {
        "add" => {
            store.create_task(project.map_or(View::Inbox, View::Project), args["title"].as_str().unwrap()).map_err(|e| e.to_string())?
        }
        "start" | "release" => {
            let id = id.unwrap();
            store.set_claim(id, agent, op == "start").map_err(|e| e.to_string())?;
            id
        }
        "block" | "unblock" => {
            let id = id.unwrap();
            store.set_blocked(id, agent, args["reason"].as_str()).map_err(|e| e.to_string())?;
            id
        }
        "complete" | "reopen" => {
            let id = id.unwrap();
            if store.task(id).unwrap().is_done() != (op == "complete") {
                store.toggle_complete(id).map_err(|e| e.to_string())?;
            }
            id
        }
        _ => return Err("Comando desconhecido.".into()),
    };
    let ops = store.take_ops();
    db::apply_as(conn, &ops, agent).map_err(|e| e.to_string())?;
    let task = store.task(id).unwrap();
    Ok((task_json(task, store.projects()), (!ops.is_empty()).then(|| Change::Task(task.clone()))))
}

type Tool = (&'static str, &'static str, &'static [&'static str], &'static [&'static str]);
const TOOLS: &[Tool] = &[
    ("projects", "List existing projects and their IDs.", &[], &[]),
    ("list", "List tasks, including completed ones by default.", &[], &["project", "status"]),
    ("get", "Get a task by ID.", &["id"], &[]),
    ("add", "Create a task in the inbox or an existing project.", &["title"], &["project", "agent"]),
    ("context", "Resume work with task details and recent activity, newest first (default 20).", &["id"], &["limit"]),
    ("block", "Mark your claimed task as blocked with a reason. Keeps ownership.", &["id", "reason"], &["agent"]),
    ("unblock", "Resume your blocked task without releasing it.", &["id"], &["agent"]),
    ("start", "Claim an open task exclusively for one agent.", &["id"], &["agent"]),
    ("release", "Release your claim without completing the task.", &["id"], &["agent"]),
    ("complete", "Mark a task done. Repeated calls are safe.", &["id"], &["agent"]),
    ("reopen", "Reopen a completed task.", &["id"], &["agent"]),
    (
        "log",
        "Append a progress note. Pass repo to capture local Git references. Explicit references take priority.",
        &["id", "message"],
        &["agent", "files", "commit", "branch", "pr", "repo"],
    ),
    ("history", "Recent activity, newest first. The default limit is 100.", &[], &["id", "today", "limit"]),
];

fn validate(op: &str, args: &Value) -> Result<()> {
    let (_, _, required, optional) = TOOLS.iter().find(|t| t.0 == op).ok_or_else(|| format!("Comando desconhecido: {op}"))?;
    let object = args.as_object().ok_or("Argumentos devem ser um objeto.")?;
    for key in *required {
        if !object.contains_key(*key) {
            return Err(format!("Falta o argumento {key}."));
        }
    }
    for (key, v) in object {
        if !required.contains(&key.as_str()) && !optional.contains(&key.as_str()) {
            return Err(format!("Argumento desconhecido: {key}"));
        }
        let valid = match key.as_str() {
            "id" => v.as_i64().is_some_and(|n| n > 0),
            "limit" => v.as_i64().is_some_and(|n| (1..=1000).contains(&n)),
            "today" => v.is_boolean(),
            "repo" => v.as_str().is_some_and(|s| std::path::Path::new(s).is_absolute()),
            "files" => v.as_array().is_some_and(|files| files.iter().all(|f| f.as_str().is_some_and(|s| !s.trim().is_empty()))),
            "status" => matches!(v.as_str(), Some("all" | "done" | "open" | "blocked" | "in_progress")),
            "agent" => {
                v.as_str().is_some_and(|s| !s.is_empty() && s == s.trim() && s.chars().count() <= 64 && !s.contains(char::is_control))
            }
            _ => v.as_str().is_some_and(|s| !s.trim().is_empty()),
        };
        if !valid {
            return Err(format!("Valor inválido para {key}."));
        }
    }
    Ok(())
}
