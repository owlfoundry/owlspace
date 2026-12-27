ALTER TABLE machines
    ADD COLUMN retired_at timestamptz,
    ADD CONSTRAINT machines_retirement_kind CHECK (
        retired_at IS NULL OR (kind = 'local_daemon' AND ownership_mode = 'owner_bound')
    );
