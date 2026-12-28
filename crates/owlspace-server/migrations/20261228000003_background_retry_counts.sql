ALTER TABLE machines ADD COLUMN binding_retry_count smallint NOT NULL DEFAULT 0
    CHECK (binding_retry_count BETWEEN 0 AND 5);
ALTER TABLE cloud_delivery_runs ADD COLUMN reconcile_error_count smallint NOT NULL DEFAULT 0
    CHECK (reconcile_error_count BETWEEN 0 AND 5);
