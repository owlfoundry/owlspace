ALTER TABLE maintenance_pass
    ADD COLUMN extension_retries jsonb NOT NULL DEFAULT '{}'::jsonb;
