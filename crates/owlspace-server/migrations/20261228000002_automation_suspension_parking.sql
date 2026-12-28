ALTER TABLE schedules ADD COLUMN write_suspension_retry_at timestamptz;
ALTER TABLE trigger_runs ADD COLUMN write_suspension_retry_at timestamptz;
