//! Comandos compartilhados entre a CLI, o servidor MCP e a janela em execução.
mod cli;
mod git;
mod ipc;
mod mcp;

use chrono::{NaiveDate, NaiveTime};
use ray_core::{db, normalize_name, DomainError, Due, Project, Store, SystemClock, Tag, Task, View, WriteOp};
use serde_json::{json, Value};

pub use cli::run;
pub use ipc::request_palette;
pub(crate) use ipc::Inbox;
#[cfg(unix)]
pub use ipc::Listener;

type Result<T> = std::result::Result<T, String>;
pub(crate) enum Change {
    Palette,
    Project(Project),
    Task { task: Box<Task>, tags: Vec<Tag>, notify: bool },
    Progress(i64, String),
}

type Reply = (Value, Option<Change>);

const MUTATIONS: &[&str] = &["create_project", "add", "update", "start", "release", "block", "unblock", "complete", "reopen", "log"];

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

// load_tags ordena por ID e ensure_tag acrescenta IDs crescentes.
fn task_json(task: &Task, projects: &[Project], tags: &[Tag]) -> Value {
    let project = task.project_id.and_then(|id| projects.iter().find(|p| p.id == id));
    json!({
        "id":task.id,"title":task.title,"notes":task.notes,"status":status(task),
        "project":project.map(|p| &p.name),"project_id":task.project_id,"claimed_by":task.claimed_by,
        "blocked_reason":task.blocked_reason,"latest_progress":task.latest_progress,
        "created_at":db::fmt_utc(&task.created_at),"updated_at":db::fmt_utc(&task.updated_at),
        "completed_by":task.completed_by, "completed_at":task.completed_at.as_ref().map(db::fmt_utc),
        "due_date":task.due.map(|d| d.date.to_string()),"due_time":task.due.and_then(|d| d.time).map(|t|t.format("%H:%M").to_string()),
        "tag_ids":task.tags,
        "tags":task.tags.iter().filter_map(|id|tags.binary_search_by_key(id, |t| t.id).ok().map(|i| &tags[i].name)).collect::<Vec<_>>()
    })
}

fn event_json(e: db::Event) -> Value {
    json!({
        "id":e.id,"task_id":e.task_id,"title":e.title,"kind":e.kind,"agent":e.agent,
        "at":e.at,"message":e.message,"commit":e.commit,"branch":e.branch,"pr":e.pr,
        "files":serde_json::from_str::<Value>(&e.files_json).unwrap_or_default()
    })
}

fn due(old: Option<Due>, args: &Value) -> Result<Option<Due>> {
    let date = match args.get("due_date") {
        None => old.map(|d| d.date),
        Some(Value::Null) => None,
        Some(v) => {
            let raw = v.as_str().unwrap();
            Some(
                NaiveDate::parse_from_str(raw, "%Y-%m-%d")
                    .ok()
                    .filter(|d| raw.len() == 10 && d.to_string() == raw)
                    .ok_or("Use uma data válida no formato AAAA-MM-DD.")?,
            )
        }
    };
    let time = match args.get("due_time") {
        None => old.and_then(|d| d.time).filter(|_| date.is_some()),
        Some(Value::Null) => None,
        Some(v) => {
            let raw = v.as_str().unwrap();
            Some(
                NaiveTime::parse_from_str(raw, "%H:%M")
                    .ok()
                    .filter(|t| t.format("%H:%M").to_string() == raw)
                    .ok_or("Use uma hora válida no formato HH:MM.")?,
            )
        }
    };
    if time.is_some() && date.is_none() {
        return Err("Informe a data para definir a hora.".into());
    }
    Ok(date.map(|date| Due { date, time }))
}

fn edit(store: &mut Store, id: i64, args: &Value) -> Result<()> {
    let task = store.task(id).unwrap().clone();
    let due = due(task.due, args)?;
    let tags = if let Some(names) = args["tags"].as_array() {
        let mut tags = Vec::new();
        for name in names {
            let project = task.project_id.ok_or("Tags exigem uma tarefa de projeto.")?;
            tags.push(store.ensure_tag(project, name.as_str().unwrap()).map_err(|e| e.to_string())?);
        }
        tags
    } else if let Some(ids) = args["tag_ids"].as_array() {
        ids.iter().map(|v| v.as_i64().unwrap()).collect()
    } else {
        task.tags
    };
    store
        .update_details(id, args["title"].as_str().unwrap_or(&task.title), args["notes"].as_str().unwrap_or(&task.notes), due, tags)
        .map_err(|e| e.to_string())
}

fn execute(conn: &mut db::Connection, op: &str, args: &Value) -> Result<Reply> {
    validate(op, args)?;
    let id = args["id"].as_i64();
    let events = |default| -> Result<Vec<Value>> {
        let limit = args["limit"].as_i64().unwrap_or(default);
        Ok(db::history(conn, id, args["today"].as_bool().unwrap_or(false), limit)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(event_json)
            .collect())
    };
    if op == "history" {
        return Ok((json!({"events":events(100)?}), None));
    }
    let mut snapshot = if op == "list" { db::load(conn) } else { db::load_for_command(conn, id) }.map_err(|e| e.to_string())?;
    if op != "list" && (args.get("tags").is_some() || args.get("tag_ids").is_some() || snapshot.tasks.iter().any(|t| !t.tags.is_empty())) {
        snapshot.tags = db::load_tags(conn).map_err(|e| e.to_string())?;
    }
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
            .map(|task| task_json(task, projects, &snapshot.tags))
            .collect();
        return Ok((json!({"tasks":rows}), None));
    }
    let agent = args["agent"].as_str().unwrap_or("cli");
    if op == "create_project" {
        let name = normalize_name(args["name"].as_str().unwrap()).ok_or("Informe o nome do projeto.")?;
        let mut existing = projects.iter().filter(|p| p.name.to_lowercase() == name.to_lowercase());
        if let Some(p) = existing.next() {
            if existing.next().is_some() {
                return Err("Nome de projeto ambíguo. Consulte os IDs em ray-task projects.".into());
            }
            return Ok((json!({"id":p.id,"name":p.name}), None));
        }
        let mut store = Store::new(snapshot, Box::new(SystemClock));
        let id = store.create_project(&name).map_err(|e| e.to_string())?;
        db::apply_as(conn, &store.take_ops(), agent).map_err(|e| e.to_string())?;
        return Ok((json!({"id":id,"name":name}), Some(Change::Project(store.project(id).unwrap().clone()))));
    }
    if let Some(id) = id {
        let task = snapshot.tasks.iter().find(|t| t.id == id).ok_or_else(|| DomainError::TaskNotFound(id).to_string())?;
        if op == "context" {
            return Ok((json!({"task": task_json(task, projects, &snapshot.tags), "events": events(20)?}), None));
        }
        if op == "get" {
            return Ok((task_json(task, projects, &snapshot.tags), None));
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
            let event = db::log_progress_with_refs(conn, id, agent, message, refs, &files.to_string()).map_err(|e| e.to_string())?;
            return Ok((event_json(event), Some(Change::Progress(id, message.into()))));
        }
    }
    let mut store = Store::new(snapshot, Box::new(SystemClock));
    let id = match op {
        "add" => {
            store.create_task(project.map_or(View::Inbox, View::Project), args["title"].as_str().unwrap()).map_err(|e| e.to_string())?
        }
        "update" => id.unwrap(),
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
                store.toggle_complete_as(id, agent).map_err(|e| e.to_string())?;
            }
            id
        }
        _ => return Err("Comando desconhecido.".into()),
    };
    if op == "update" || op == "add" {
        edit(&mut store, id, args)?;
    }
    let mut ops = store.take_ops();
    let task = store.task(id).unwrap();
    if op == "add" && ops.len() > 1 {
        // A criação e os detalhes produzem uma única tarefa e um único evento.
        ops.retain(|op| matches!(op, WriteOp::UpsertTag(_)));
        ops.push(WriteOp::UpsertTask(task.clone()));
    }
    db::apply_as(conn, &ops, agent).map_err(|e| e.to_string())?;
    let change = (!ops.is_empty()).then(|| {
        let tags = ops
            .into_iter()
            .filter_map(|op| match op {
                WriteOp::UpsertTag(t) => Some(t),
                _ => None,
            })
            .collect();
        Change::Task { task: Box::new(task.clone()), tags, notify: matches!(op, "block" | "complete") }
    });
    Ok((task_json(task, store.projects(), store.tags()), change))
}

type Tool = (&'static str, &'static str, &'static [&'static str], &'static [&'static str]);
const TOOLS: &[Tool] = &[
    ("projects", "List existing projects and their IDs.", &[], &[]),
    ("create_project", "Create a project or return an existing project with the same name.", &["name"], &["agent"]),
    ("list", "List tasks, including completed ones by default.", &[], &["project", "status"]),
    ("get", "Get a task by ID.", &["id"], &[]),
    (
        "add",
        "Create a task in the inbox or an existing project.",
        &["title"],
        &["project", "notes", "due_date", "due_time", "tags", "tag_ids", "agent"],
    ),
    (
        "update",
        "Edit a task. Omitted fields stay unchanged. Use tags or tag_ids to replace project tags.",
        &["id"],
        &["title", "notes", "due_date", "due_time", "tags", "tag_ids", "agent"],
    ),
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

fn valid_agent(s: &str) -> bool {
    !s.is_empty() && s == s.trim() && s.chars().count() <= 64 && !s.chars().any(char::is_control)
}

fn validate(op: &str, args: &Value) -> Result<()> {
    let (_, _, required, optional) = TOOLS.iter().find(|t| t.0 == op).ok_or_else(|| format!("Comando desconhecido: {op}"))?;
    let object = args.as_object().ok_or("Argumentos devem ser um objeto.")?;
    if op == "update" && !object.keys().any(|k| k != "id" && k != "agent") {
        return Err("Informe pelo menos um campo para editar.".into());
    }
    if object.contains_key("tags") && object.contains_key("tag_ids") {
        return Err("Use tags ou tag_ids, não ambos.".into());
    }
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
            "notes" => v.is_string(),
            "due_date" | "due_time" => v.is_null() || v.is_string(),
            "tag_ids" => v.as_array().is_some_and(|ids| ids.iter().all(|id| id.as_i64().is_some_and(|i| i > 0))),
            "tags" | "files" => v.as_array().is_some_and(|files| files.iter().all(|f| f.as_str().is_some_and(|s| !s.trim().is_empty()))),
            "status" => matches!(v.as_str(), Some("all" | "done" | "open" | "blocked" | "in_progress")),
            "agent" => v.as_str().is_some_and(valid_agent),
            _ => v.as_str().is_some_and(|s| !s.trim().is_empty()),
        };
        if !valid {
            return Err(format!("Valor inválido para {key}."));
        }
    }
    Ok(())
}
