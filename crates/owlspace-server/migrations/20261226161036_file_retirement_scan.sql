ALTER TABLE due_scan_cursors DROP CONSTRAINT due_scan_cursors_queue_check;
ALTER TABLE due_scan_cursors ADD CONSTRAINT due_scan_cursors_queue_check
    CHECK (queue IN ('dispatch', 'status', 'schedule', 'trigger', 'file-intent', 'file-blob', 'notifications', 'carrier-expiry', 'file-retirement'));
INSERT INTO due_scan_cursors (queue) VALUES ('file-retirement');
