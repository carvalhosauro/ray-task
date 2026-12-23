ALTER TABLE tasks ADD COLUMN blocked_reason TEXT CHECK (
    blocked_reason IS NULL OR (claimed_by IS NOT NULL AND length(trim(blocked_reason)) > 0)
);
ALTER TABLE activity ADD COLUMN branch TEXT;
ALTER TABLE activity ADD COLUMN pr TEXT;

-- Concluir ou liberar já gera um evento próprio no gatilho task_updated.
CREATE TRIGGER task_block_changed AFTER UPDATE OF blocked_reason ON tasks
WHEN OLD.blocked_reason IS NOT NEW.blocked_reason AND OLD.claimed_by IS NEW.claimed_by
BEGIN
    INSERT INTO activity(task_id, title, kind, message)
    VALUES (NEW.id, NEW.title,
        CASE WHEN NEW.blocked_reason IS NULL THEN 'unblocked' ELSE 'blocked' END,
        NEW.blocked_reason);
END;

CREATE INDEX activity_progress ON activity(task_id, id) WHERE kind IN ('started', 'progress');
