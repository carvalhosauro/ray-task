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
