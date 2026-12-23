use ray_core::{db, DomainError, Store, SystemClock, View, WriteOp};

#[test]
fn migration_preserves_existing_rows_and_only_imports_known_events() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("ray-task.db");
    let old = db::Connection::open(&file).unwrap();
    old.execute_batch(include_str!("../src/migrations/001_init.sql")).unwrap();
    old.execute_batch(include_str!("../src/migrations/002_settings.sql")).unwrap();
    old.execute_batch(
        "PRAGMA user_version=2;
        INSERT INTO tasks(id,title,sort_order,created_at,updated_at,completed_at)
        VALUES(5,'Antes',1,'2020-01-01T13:00:00Z','2020-01-02T13:00:00Z','2020-01-02T13:00:00Z'),
              (9,'Aberta',2,'2020-01-03T13:00:00Z','2020-01-03T13:00:00Z',NULL);",
    )
    .unwrap();
    drop(old);
    assert!(db::open_reader(&file).is_err());
    let conn = db::open(&file).unwrap();
    let snap = db::load(&conn).unwrap();
    assert!(snap.tasks[0].is_done());
    assert_eq!(snap.tasks[0].completed_by.as_deref(), Some("import"));
    assert_eq!(snap.tasks[1].completed_by, None);
    assert_eq!(snap.tasks[1].claimed_by, None);
    let events = db::history(&conn, None, false, 10).unwrap();
    assert_eq!(events.len(), 3);
    assert_eq!(events[1].kind, "completed");
    assert_eq!(events[1].at, "2020-01-02T13:00:00Z");
    assert!(events.iter().all(|e| e.agent == "import"));
    assert!(db::history(&conn, Some(5), true, 1).unwrap().is_empty());
    let backup = db::Connection::open(file.with_extension("db.bak")).unwrap();
    assert_eq!(backup.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
    drop(conn);
    let reopened = db::open(&file).unwrap();
    assert_eq!(db::history(&reopened, None, false, 10).unwrap().len(), 3);
}

#[test]
fn desktop_undo_keeps_claim_and_deleted_ids_are_never_reused() {
    let mut conn = db::open_in_memory().unwrap();
    let mut store = Store::new(db::load(&conn).unwrap(), Box::new(SystemClock));
    let id = store.create_task(View::Inbox, "Original").unwrap();
    db::apply_all(&mut conn, &store.take_ops()).unwrap();
    store.set_claim(id, "a", true).unwrap();
    assert!(matches!(store.set_claim(id, "b", false), Err(DomainError::Claimed(_, _))));
    db::apply_as(&mut conn, &store.take_ops(), "a").unwrap();
    store.toggle_complete(id).unwrap();
    assert!(matches!(store.set_claim(id, "a", true), Err(DomainError::AlreadyDone(_))));
    assert!(store.undo());
    assert_eq!(store.task(id).unwrap().claimed_by.as_deref(), Some("a"));
    store.update_text(id, "Editada", "Notas").unwrap();
    store.delete_task(id).unwrap();
    assert!(store.undo());
    store.delete_task(id).unwrap();
    db::apply_all(&mut conn, &store.take_ops()).unwrap();
    let rows = db::history(&conn, Some(id), false, 20).unwrap();
    assert_eq!(
        rows.iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(),
        ["deleted", "restored", "deleted", "updated", "reopened", "completed", "started", "created"]
    );
    assert_eq!(rows[6].agent, "a");
    assert_eq!(rows[5].agent, "desktop");
    let mut restored = Store::new(db::load(&conn).unwrap(), Box::new(SystemClock));
    assert!(restored.create_task(View::Inbox, "Nova").unwrap() > id);
    assert!(db::log_progress(&conn, id, "a", "Tarde", None, "[]").is_err());
}

#[test]
fn failed_transaction_leaves_no_phantom_activity() {
    let mut conn = db::open_in_memory().unwrap();
    let mut store = Store::new(db::load(&conn).unwrap(), Box::new(SystemClock));
    let id = store.create_task(View::Inbox, "Teste").unwrap();
    let mut ops = store.take_ops();
    let mut bad = store.task(id).unwrap().clone();
    bad.project_id = Some(999);
    ops.push(WriteOp::UpsertTask(bad));
    assert!(db::apply_as(&mut conn, &ops, "a").is_err());
    assert!(db::history(&conn, None, false, 100).unwrap().is_empty());
    assert!(db::load(&conn).unwrap().tasks.is_empty());
}

#[test]
fn blocks_require_ownership_survive_undo_and_end_on_handoff() {
    let mut conn = db::open_in_memory().unwrap();
    let mut store = Store::new(db::load(&conn).unwrap(), Box::new(SystemClock));
    let id = store.create_task(View::Inbox, "Revisão").unwrap();
    assert_eq!(store.set_blocked(id, "a", Some("motivo")), Err(DomainError::NotClaimed(id)));
    store.set_claim(id, "a", true).unwrap();
    assert!(matches!(store.set_blocked(id, "b", None), Err(DomainError::Claimed(_, _))));
    assert_eq!(store.set_blocked(id, "a", Some(" ")), Err(DomainError::EmptyReason));
    store.set_blocked(id, "a", Some(" Falta acesso ")).unwrap();
    store.set_blocked(id, "a", Some("Falta acesso")).unwrap();
    db::apply_as(&mut conn, &store.take_ops(), "a").unwrap();
    let blocked = db::load(&conn).unwrap();
    assert_eq!(blocked.tasks[0].blocked_reason.as_deref(), Some("Falta acesso"));
    let mut store = Store::new(blocked, Box::new(SystemClock));
    store.toggle_complete(id).unwrap();
    assert!(store.task(id).unwrap().blocked_reason.is_none());
    assert!(store.undo());
    assert_eq!(store.task(id).unwrap().blocked_reason.as_deref(), Some("Falta acesso"));
    db::apply_all(&mut conn, &store.take_ops()).unwrap();
    store.set_claim(id, "a", false).unwrap();
    db::apply_as(&mut conn, &store.take_ops(), "a").unwrap();
    assert!(db::load(&conn).unwrap().tasks[0].blocked_reason.is_none());
    let events = db::history(&conn, Some(id), false, 10).unwrap();
    assert_eq!(
        events.iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(),
        ["released", "reopened", "completed", "blocked", "started", "created"]
    );
    assert_eq!(events[3].message.as_deref(), Some("Falta acesso"));
}

#[test]
fn migration_from_v3_retains_progress_and_hides_old_messages_after_reclaim() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ray-task.db");
    let old = db::Connection::open(&path).unwrap();
    old.execute_batch(include_str!("../src/migrations/001_init.sql")).unwrap();
    old.execute_batch(include_str!("../src/migrations/002_settings.sql")).unwrap();
    old.execute_batch(include_str!("../src/migrations/003_activity.sql")).unwrap();
    old.execute_batch(
        "PRAGMA user_version=3;
        INSERT INTO tasks(id,title,sort_order,created_at,updated_at) VALUES (1,'Legacy',1,'2026-12-01T13:00:00Z','2026-12-01T13:00:00Z');
        UPDATE tasks SET claimed_by='a';
        INSERT INTO activity(task_id,title,kind,agent,message) VALUES (1,'Legacy','progress','a','Etapa 1');",
    )
    .unwrap();
    drop(old);
    let mut conn = db::open(&path).unwrap();
    let backup = db::Connection::open(path.with_extension("db.bak")).unwrap();
    assert_eq!(backup.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 3);
    let snapshot = db::load(&conn).unwrap();
    assert_eq!(snapshot.tasks[0].latest_progress.as_deref(), Some("Etapa 1"));
    let mut store = Store::new(snapshot, Box::new(SystemClock));
    store.set_claim(1, "a", false).unwrap();
    store.set_claim(1, "a", true).unwrap();
    db::apply_as(&mut conn, &store.take_ops(), "a").unwrap();
    assert!(db::load(&conn).unwrap().tasks[0].latest_progress.is_none());
    assert_eq!(db::history(&conn, Some(1), false, 10).unwrap()[2].message.as_deref(), Some("Etapa 1"));
}

#[test]
fn tags_only_changes_are_recorded_per_task_without_duplicate_events() {
    let mut conn = db::open_in_memory().unwrap();
    let mut store = Store::new(db::load(&conn).unwrap(), Box::new(SystemClock));
    let project = store.create_project("Loja").unwrap();
    let tag = store.ensure_tag(project, "API").unwrap();
    let a = store.create_task(View::Project(project), "A").unwrap();
    let b = store.create_task(View::Project(project), "B").unwrap();
    db::apply_as(&mut conn, &store.take_ops(), "codex").unwrap();
    store.add_tag(a, tag).unwrap();
    store.add_tag(b, tag).unwrap();
    let ops = store.take_ops();
    db::apply_as(&mut conn, &ops, "codex").unwrap();
    db::apply_as(&mut conn, &ops, "other").unwrap();
    for id in [a, b] {
        let events = db::history(&conn, Some(id), false, 10).unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].kind, "updated");
        assert_eq!(events[0].agent, "codex");
    }
}
