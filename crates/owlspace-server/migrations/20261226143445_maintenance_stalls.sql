ALTER TABLE maintenance_pass
    ADD COLUMN kind_stalls jsonb NOT NULL DEFAULT '{}',
    ADD COLUMN extension_stalls jsonb NOT NULL DEFAULT '{}',
    ADD COLUMN replay_progress boolean NOT NULL DEFAULT false;

ALTER TABLE due_scan_cursors DROP CONSTRAINT due_scan_cursors_queue_check;
ALTER TABLE due_scan_cursors ADD CONSTRAINT due_scan_cursors_queue_check
    CHECK (queue IN ('dispatch', 'status', 'schedule', 'trigger', 'file-intent', 'file-blob', 'notifications', 'carrier-expiry'));
INSERT INTO due_scan_cursors (queue) VALUES ('notifications'), ('carrier-expiry');
