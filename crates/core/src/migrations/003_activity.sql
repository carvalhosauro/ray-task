ALTER TABLE tasks ADD COLUMN claimed_by TEXT CHECK (claimed_by IS NULL OR completed_at IS NULL);

-- O histórico sobrevive à exclusão da tarefa. Os títulos ficam no banco local.
CREATE TABLE activity (
    id INTEGER PRIMARY KEY,
    task_id INTEGER NOT NULL,
    title TEXT NOT NULL,
    kind TEXT NOT NULL,
    agent TEXT NOT NULL DEFAULT 'desktop',
    at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    message TEXT,
    commit_ref TEXT,
    files TEXT NOT NULL DEFAULT '[]'
);
CREATE INDEX tasks_sort ON tasks(sort_order);
CREATE INDEX activity_task ON activity(task_id, id);

-- Só é possível reconstruir criação e conclusão das tarefas que ainda existem.
INSERT INTO activity(task_id, title, kind, agent, at)
SELECT id, title, 'created', 'import', created_at FROM tasks
UNION ALL
SELECT id, title, 'completed', 'import', completed_at FROM tasks WHERE completed_at IS NOT NULL
ORDER BY 5, 1;

CREATE TRIGGER task_created AFTER INSERT ON tasks BEGIN
    INSERT INTO activity(task_id, title, kind)
    VALUES (NEW.id, NEW.title,
            CASE WHEN EXISTS (SELECT 1 FROM activity WHERE task_id=NEW.id) THEN 'restored' ELSE 'created' END);
END;

CREATE TRIGGER task_updated AFTER UPDATE ON tasks
WHEN OLD.completed_at IS NOT NEW.completed_at OR OLD.claimed_by IS NOT NEW.claimed_by
  OR OLD.title IS NOT NEW.title OR OLD.notes IS NOT NEW.notes OR OLD.project_id IS NOT NEW.project_id
  OR OLD.due_date IS NOT NEW.due_date OR OLD.due_time IS NOT NEW.due_time
BEGIN
    INSERT INTO activity(task_id, title, kind) VALUES (NEW.id, NEW.title,
        CASE WHEN OLD.completed_at IS NULL AND NEW.completed_at IS NOT NULL THEN 'completed'
             WHEN OLD.completed_at IS NOT NULL AND NEW.completed_at IS NULL THEN 'reopened'
             WHEN OLD.claimed_by IS NULL AND NEW.claimed_by IS NOT NULL THEN 'started'
             WHEN OLD.claimed_by IS NOT NULL AND NEW.claimed_by IS NULL THEN 'released'
             ELSE 'updated' END);
END;

CREATE TRIGGER task_deleted AFTER DELETE ON tasks BEGIN
    INSERT INTO activity(task_id, title, kind) VALUES (OLD.id, OLD.title, 'deleted');
END;
