ALTER TABLE machines
    ADD COLUMN binding_retry_count smallint NOT NULL DEFAULT 0,
    ADD CONSTRAINT machines_binding_retry_count_range
        CHECK (binding_retry_count BETWEEN 0 AND 5) NOT VALID;
ALTER TABLE cloud_delivery_runs
    ADD COLUMN reconcile_error_count smallint NOT NULL DEFAULT 0,
    ADD CONSTRAINT cloud_delivery_runs_reconcile_error_count_range
        CHECK (reconcile_error_count BETWEEN 0 AND 5) NOT VALID;
