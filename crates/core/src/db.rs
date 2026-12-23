use std::collections::HashMap;
use std::path::Path;

use chrono::{DateTime, NaiveDate, NaiveTime, SecondsFormat, Utc};
pub use rusqlite::Connection;
use rusqlite::{params, OpenFlags, Transaction};

use crate::model::{Due, Project, Snapshot, Tag, TagId, Task, TaskId};
use crate::ops::WriteOp;

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("erro do SQLite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("erro de arquivo: {0}")]
    Io(#[from] std::io::Error),
    #[error("dado inválido no banco: {0}")]
    Corrupt(String),
    #[error("o banco foi criado por uma versão mais nova do ray-task (schema {found}, suportado {supported})")]
    TooNew { found: i64, supported: i64 },
}

const MIGRATIONS: &[&str] = &[
    include_str!("migrations/001_init.sql"),
    include_str!("migrations/002_settings.sql"),
    include_str!("migrations/003_activity.sql"),
    include_str!("migrations/004_agent_status.sql"),
];
pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

/// Abre (criando pastas e arquivo se preciso), faz backup se houver migration pendente e migra.
pub fn open(path: &Path) -> Result<Connection, DbError> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut conn = Connection::open(path)?;
    configure(&conn)?;
    let version = user_version(&conn)?;
    if version > 0 && version < SCHEMA_VERSION {
        backup(&conn, &path.with_extension("db.bak"))?;
    }
    migrate(&mut conn)?;
    Ok(conn)
}

/// Leitura consistente com a janela aberta, sem migrações ou alterações no banco.
pub fn open_reader(path: &Path) -> Result<Connection, DbError> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    conn.execute_batch("BEGIN")?;
    if user_version(&conn)? != SCHEMA_VERSION {
        return Err(DbError::Corrupt("versão do banco incompatível, aguarde a abertura da janela".into()));
    }
    Ok(conn)
}

pub fn open_in_memory() -> Result<Connection, DbError> {
    let mut conn = Connection::open_in_memory()?;
    configure(&conn)?;
    migrate(&mut conn)?;
    Ok(conn)
}

fn configure(conn: &Connection) -> Result<(), DbError> {
    conn.pragma_update(None, "foreign_keys", true)?;
    conn.pragma_update_and_check(None, "journal_mode", "WAL", |_| Ok(()))?;
    Ok(())
}

fn user_version(conn: &Connection) -> Result<i64, DbError> {
    Ok(conn.pragma_query_value(None, "user_version", |r| r.get(0))?)
}

pub fn migrate(conn: &mut Connection) -> Result<(), DbError> {
    let current = user_version(conn)?;
    if current > SCHEMA_VERSION {
        return Err(DbError::TooNew { found: current, supported: SCHEMA_VERSION });
    }
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (index + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

/// Cópia consistente (inclui o que ainda está no WAL). Sobrescreve `dest`.
pub fn backup(conn: &Connection, dest: &Path) -> Result<(), DbError> {
    match std::fs::remove_file(dest) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    conn.execute("VACUUM INTO ?1", [dest.to_string_lossy().to_string()])?;
    Ok(())
}

pub fn load(conn: &Connection) -> Result<Snapshot, DbError> {
    let mut snap = load_projects(conn)?;
    load_tasks(conn, &mut snap, None)?;
    snap.tags = load_tags(conn)?;

    let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows {
        let (key, value) = row?;
        if let Err(error) = snap.settings.apply(&key, &value) {
            tracing::warn!(%key, %value, %error, "configuração inválida, usando o padrão");
        }
    }
    Ok(snap)
}

pub fn load_tags(conn: &Connection) -> Result<Vec<Tag>, DbError> {
    let mut tags = Vec::new();
    let mut stmt = conn.prepare("SELECT id, project_id, name, color FROM tags ORDER BY id")?;
    let rows = stmt.query_map([], |r| Ok(Tag { id: r.get(0)?, project_id: r.get(1)?, name: r.get(2)?, color: r.get(3)? }))?;
    for row in rows {
        tags.push(row?);
    }

    Ok(tags)
}

/// Para comandos pontuais, carrega apenas os projetos e a tarefa solicitada.
/// A criação precisa dos contadores, inclusive quando a última tarefa foi apagada.
pub fn load_for_command(conn: &Connection, id: Option<TaskId>) -> Result<Snapshot, DbError> {
    let mut snap = load_projects(conn)?;
    if id.is_some() {
        load_tasks(conn, &mut snap, id)?;
    } else {
        snap.last_task_sort = conn.query_row("SELECT COALESCE(MAX(sort_order),0) FROM tasks", [], |r| r.get(0))?;
    }
    Ok(snap)
}

fn load_projects(conn: &Connection) -> Result<Snapshot, DbError> {
    let mut snap = Snapshot {
        last_task_id: conn.query_row("SELECT COALESCE(MAX(task_id),0) FROM activity", [], |r| r.get(0))?,
        ..Snapshot::default()
    };

    let mut stmt = conn.prepare("SELECT id, name, color, sort_order, created_at FROM projects ORDER BY sort_order, id")?;
    let rows = stmt.query_map([], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?, r.get::<_, String>(4)?))
    })?;
    for row in rows {
        let (id, name, color, sort_order, created_at) = row?;
        snap.projects.push(Project { id, name, color, sort_order, created_at: parse_utc(&created_at)? });
    }

    Ok(snap)
}

fn load_tasks(conn: &Connection, snap: &mut Snapshot, id: Option<TaskId>) -> Result<(), DbError> {
    let mut tags_by_task: HashMap<TaskId, Vec<TagId>> = HashMap::new();
    // Duas consultas estáticas para manter o uso do índice por ID.
    let (tag_sql, task_where) = match id {
        Some(_) => ("SELECT task_id, tag_id FROM task_tags WHERE task_id=?1 ORDER BY tag_id", "WHERE id=?1"),
        None => ("SELECT task_id, tag_id FROM task_tags ORDER BY tag_id", ""),
    };
    let mut stmt = conn.prepare(tag_sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(id), |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
    for row in rows {
        let (task_id, tag_id) = row?;
        tags_by_task.entry(task_id).or_default().push(tag_id);
    }

    let mut stmt = conn.prepare(&format!(
        "SELECT id, project_id, title, notes, due_date, due_time, completed_at, sort_order, created_at, updated_at, claimed_by, blocked_reason,
         CASE WHEN claimed_by IS NOT NULL THEN (
             SELECT CASE WHEN kind='progress' AND agent=tasks.claimed_by THEN message END
             FROM activity WHERE task_id=tasks.id AND kind IN ('started', 'progress') ORDER BY id DESC LIMIT 1
         ) END,
         CASE WHEN completed_at IS NOT NULL THEN (
             SELECT agent FROM activity WHERE task_id=tasks.id AND kind='completed' ORDER BY id DESC LIMIT 1
         ) END
         FROM tasks {task_where} ORDER BY sort_order, id",
    ))?;
    let rows = stmt.query_map(rusqlite::params_from_iter(id), |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, Option<i64>>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, Option<String>>(4)?,
            r.get::<_, Option<String>>(5)?,
            r.get::<_, Option<String>>(6)?,
            r.get::<_, i64>(7)?,
            r.get::<_, String>(8)?,
            r.get::<_, String>(9)?,
            r.get::<_, Option<String>>(10)?,
            r.get::<_, Option<String>>(11)?,
            r.get::<_, Option<String>>(12)?,
            r.get::<_, Option<String>>(13)?,
        ))
    })?;
    for row in rows {
        let (
            id,
            project_id,
            title,
            notes,
            due_date,
            due_time,
            completed_at,
            sort_order,
            created_at,
            updated_at,
            claimed_by,
            blocked_reason,
            latest_progress,
            completed_by,
        ) = row?;
        let due = match due_date {
            Some(date) => Some(Due { date: parse_date(&date)?, time: due_time.as_deref().map(parse_time).transpose()? }),
            None => None,
        };
        snap.tasks.push(Task {
            id,
            project_id,
            title,
            notes,
            due,
            completed_at: completed_at.as_deref().map(parse_utc).transpose()?,
            claimed_by,
            blocked_reason,
            latest_progress,
            completed_by,
            sort_order,
            created_at: parse_utc(&created_at)?,
            updated_at: parse_utc(&updated_at)?,
            tags: tags_by_task.remove(&id).unwrap_or_default(),
        });
    }

    Ok(())
}

/// Aplica uma operação na sua própria transação.
pub fn apply(conn: &mut Connection, op: &WriteOp) -> Result<(), DbError> {
    let tx = conn.transaction()?;
    apply_in(&tx, op)?;
    tx.commit()?;
    Ok(())
}

/// Aplica várias operações numa transação só (usado em testes e cargas grandes).
pub fn apply_all(conn: &mut Connection, ops: &[WriteOp]) -> Result<(), DbError> {
    let tx = conn.transaction()?;
    for op in ops {
        apply_in(&tx, op)?;
    }
    tx.commit()?;
    Ok(())
}

fn apply_in(tx: &Transaction, op: &WriteOp) -> Result<(), DbError> {
    match op {
        WriteOp::UpsertProject(p) => {
            tx.execute(
                "INSERT INTO projects (id, name, color, sort_order, created_at) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(id) DO UPDATE SET name = excluded.name, color = excluded.color, sort_order = excluded.sort_order",
                params![p.id, p.name, p.color, p.sort_order, fmt_utc(&p.created_at)],
            )?;
        }
        WriteOp::DeleteProject(id) => {
            tx.execute("DELETE FROM projects WHERE id = ?1", [id])?;
        }
        WriteOp::UpsertTag(t) => {
            tx.execute(
                "INSERT INTO tags (id, project_id, name, color) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(id) DO UPDATE SET name = excluded.name, color = excluded.color",
                params![t.id, t.project_id, t.name, t.color],
            )?;
        }
        WriteOp::DeleteTag(id) => {
            tx.execute("DELETE FROM tags WHERE id = ?1", [id])?;
        }
        WriteOp::UpsertTask(t) => {
            tx.execute(
                "INSERT INTO tasks (id, project_id, title, notes, due_date, due_time, completed_at, sort_order, created_at, updated_at, claimed_by, blocked_reason)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT(id) DO UPDATE SET
                   project_id = excluded.project_id, title = excluded.title, notes = excluded.notes,
                   due_date = excluded.due_date, due_time = excluded.due_time, completed_at = excluded.completed_at,
                   sort_order = excluded.sort_order, updated_at = excluded.updated_at, claimed_by = excluded.claimed_by, blocked_reason = excluded.blocked_reason",
                params![
                    t.id,
                    t.project_id,
                    t.title,
                    t.notes,
                    t.due.map(|d| d.date.format("%Y-%m-%d").to_string()),
                    t.due.and_then(|d| d.time).map(|tm| tm.format("%H:%M").to_string()),
                    t.completed_at.as_ref().map(fmt_utc),
                    t.sort_order,
                    fmt_utc(&t.created_at),
                    fmt_utc(&t.updated_at),
                    t.claimed_by,
                    t.blocked_reason,
                ],
            )?;
            tx.execute("DELETE FROM task_tags WHERE task_id = ?1", [t.id])?;
            for tag in &t.tags {
                tx.execute("INSERT INTO task_tags (task_id, tag_id) VALUES (?1, ?2)", [t.id, *tag])?;
            }
        }
        WriteOp::DeleteTask(id) => {
            tx.execute("DELETE FROM tasks WHERE id = ?1", [id])?;
        }
        WriteOp::SetSetting { key, value } => {
            tx.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )?;
        }
    }
    Ok(())
}

pub fn fmt_utc(d: &DateTime<Utc>) -> String {
    d.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn parse_utc(s: &str) -> Result<DateTime<Utc>, DbError> {
    DateTime::parse_from_rfc3339(s).map(|d| d.with_timezone(&Utc)).map_err(|e| DbError::Corrupt(format!("data/hora '{s}': {e}")))
}

fn parse_date(s: &str) -> Result<NaiveDate, DbError> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|e| DbError::Corrupt(format!("data '{s}': {e}")))
}

fn parse_time(s: &str) -> Result<NaiveTime, DbError> {
    NaiveTime::parse_from_str(s, "%H:%M").map_err(|e| DbError::Corrupt(format!("hora '{s}': {e}")))
}

/// Grava a alteração e atribui os eventos gerados pelos gatilhos na mesma transação.
pub fn apply_as(conn: &mut Connection, ops: &[WriteOp], agent: &str) -> Result<(), DbError> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let last: i64 = tx.query_row("SELECT COALESCE(MAX(id),0) FROM activity", [], |r| r.get(0))?;
    for op in ops {
        // O gatilho task_updated não vê task_tags. Confira a diferença antes de substituir as associações.
        let changed_tags = match op {
            WriteOp::UpsertTask(task) if task.project_id.is_some() => {
                let mut stmt = tx.prepare("SELECT tag_id FROM task_tags WHERE task_id=?1 ORDER BY tag_id")?;
                let ids = stmt.query_map([task.id], |row| row.get::<_, i64>(0))?.collect::<Result<Vec<_>, _>>()?;
                (ids != task.tags).then_some(task)
            }
            _ => None,
        };
        apply_in(&tx, op)?;
        if let Some(task) = changed_tags {
            tx.execute(
                "INSERT INTO activity(task_id,title,kind)
                 SELECT ?1,?2,'updated' WHERE NOT EXISTS (SELECT 1 FROM activity WHERE task_id=?1 AND id>?3)",
                params![task.id, task.title, last],
            )?;
        }
    }
    tx.execute("UPDATE activity SET agent=?1 WHERE id>?2", params![agent, last])?;
    tx.commit()?;
    Ok(())
}

pub struct Event {
    pub id: i64,
    pub task_id: TaskId,
    pub title: String,
    pub kind: String,
    pub agent: String,
    pub at: String,
    pub message: Option<String>,
    pub commit: Option<String>,
    pub files_json: String,
    pub branch: Option<String>,
    pub pr: Option<String>,
}

#[derive(Default)]
pub struct GitRefs<'a> {
    pub commit: Option<&'a str>,
    pub branch: Option<&'a str>,
    pub pr: Option<&'a str>,
}

pub fn log_progress(
    conn: &Connection,
    id: TaskId,
    agent: &str,
    message: &str,
    commit: Option<&str>,
    files_json: &str,
) -> Result<(), DbError> {
    log_progress_with_refs(conn, id, agent, message, GitRefs { commit, ..GitRefs::default() }, files_json).map(|_| ())
}

pub fn log_progress_with_refs(
    conn: &Connection,
    id: TaskId,
    agent: &str,
    message: &str,
    refs: GitRefs<'_>,
    files_json: &str,
) -> Result<Event, DbError> {
    conn.query_row(
        "INSERT INTO activity(task_id,title,kind,agent,message,commit_ref,files,branch,pr)
         SELECT id,title,'progress',?2,?3,?4,?5,?6,?7 FROM tasks WHERE id=?1 AND (claimed_by IS NULL OR claimed_by=?2)
         RETURNING id,task_id,title,kind,agent,at,message,commit_ref,files,branch,pr",
        params![id, agent, message, refs.commit, files_json, refs.branch, refs.pr],
        read_event,
    )
    .map_err(DbError::from)
}

fn read_event(row: &rusqlite::Row<'_>) -> rusqlite::Result<Event> {
    Ok(Event {
        id: row.get(0)?,
        task_id: row.get(1)?,
        title: row.get(2)?,
        kind: row.get(3)?,
        agent: row.get(4)?,
        at: row.get(5)?,
        message: row.get(6)?,
        commit: row.get(7)?,
        files_json: row.get(8)?,
        branch: row.get(9)?,
        pr: row.get(10)?,
    })
}

pub fn history(conn: &Connection, id: Option<TaskId>, today: bool, limit: i64) -> Result<Vec<Event>, DbError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT id,task_id,title,kind,agent,at,message,commit_ref,files,branch,pr FROM activity
         WHERE {filter} (NOT ?2 OR date(at,'localtime')=date('now','localtime'))
         ORDER BY id DESC LIMIT ?3",
        filter = if id.is_some() { "task_id=?1 AND" } else { "" }
    ))?;
    let rows = stmt.query_map(params![id, today, limit], read_event)?;
    Ok(rows.collect::<Result<_, _>>()?)
}
