-- Keep isolated context instances addressable without reserving their former logical key.
ALTER TABLE cloud_context_bindings DROP CONSTRAINT cloud_context_bindings_pkey;
ALTER TABLE cloud_context_bindings ADD COLUMN id uuid NOT NULL DEFAULT gen_random_uuid();
ALTER TABLE cloud_context_bindings ADD PRIMARY KEY (organization_id, workspace_id, id);
CREATE UNIQUE INDEX cloud_context_bindings_active_key
    ON cloud_context_bindings (organization_id, workspace_id, scope_kind, scope_id, agent_id, thread_epoch, machine_id, binding_revision)
    WHERE isolated_at IS NULL;

ALTER TABLE cloud_delivery_runs
    ADD COLUMN offer_json jsonb,
    ADD COLUMN binding_json jsonb,
    ADD COLUMN auto_approve boolean NOT NULL DEFAULT true,
    ADD COLUMN context_binding_id uuid,
    ADD COLUMN submit_input jsonb,
    ADD COLUMN context_create_started_at timestamptz,
    ADD COLUMN external_operation text CHECK (external_operation IN ('create', 'submit')),
    ADD COLUMN approval_ids jsonb,
    ADD COLUMN stop_attempts integer NOT NULL DEFAULT 0 CHECK (stop_attempts >= 0),
    ADD FOREIGN KEY (organization_id, workspace_id, context_binding_id)
        REFERENCES cloud_context_bindings (organization_id, workspace_id, id);
CREATE INDEX cloud_delivery_runs_active_context
    ON cloud_delivery_runs (organization_id, workspace_id, context_binding_id)
    WHERE context_binding_id IS NOT NULL AND state NOT IN ('succeeded', 'failed', 'superseded', 'stopped');

DROP INDEX cloud_delivery_runs_due;
CREATE INDEX cloud_delivery_runs_due ON cloud_delivery_runs (GREATEST(next_poll_at, worker_lease_until))
    WHERE offer_json IS NOT NULL AND state NOT IN ('succeeded', 'failed', 'superseded', 'stopped');
