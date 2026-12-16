-- OwlSpace Core: bring-your-own cloud managed Agent connections and durable execution state.

CREATE TABLE cloud_service_connections (
    organization_id uuid NOT NULL,
    machine_id uuid NOT NULL,
    provider_kind text NOT NULL CHECK (provider_kind IN ('a13n_service', 'anthropic_managed', 'openai_agents')),
    base_url text NOT NULL,
    external_scope_id text,
    encrypted_api_key bytea NOT NULL,
    encrypted_webhook_secret bytea,
    key_version smallint NOT NULL DEFAULT 1 CHECK (key_version >= 1),
    catalog_json jsonb,
    catalog_refreshed_at timestamptz,
    configuration_revision bigint NOT NULL DEFAULT 1 CHECK (configuration_revision >= 1),
    disconnected_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    workspace_scope text NOT NULL DEFAULT 'selected_workspaces'
        CHECK (workspace_scope IN ('all_workspaces', 'selected_workspaces')),
    PRIMARY KEY (organization_id, machine_id),
    -- Public webhook lookup and exclusive executor routing retain this identity after disconnect.
    UNIQUE (machine_id),
    FOREIGN KEY (organization_id, machine_id) REFERENCES machines (organization_id, id)
);

CREATE TABLE cloud_agent_bindings (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    agent_id uuid NOT NULL,
    machine_id uuid NOT NULL,
    binding_revision bigint NOT NULL DEFAULT 1 CHECK (binding_revision >= 1),
    binding_json jsonb NOT NULL,
    auto_approve boolean NOT NULL DEFAULT true,
    verified_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    PRIMARY KEY (organization_id, workspace_id, agent_id),
    FOREIGN KEY (organization_id, workspace_id, machine_id, agent_id)
        REFERENCES agents (organization_id, workspace_id, machine_id, id),
    FOREIGN KEY (organization_id, machine_id) REFERENCES cloud_service_connections (organization_id, machine_id)
);
CREATE INDEX cloud_agent_bindings_machine ON cloud_agent_bindings (organization_id, machine_id);

CREATE TABLE cloud_context_bindings (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    scope_kind text NOT NULL CHECK (scope_kind IN ('card', 'channel', 'automation')),
    scope_id uuid NOT NULL,
    agent_id uuid NOT NULL,
    -- Card and Automation keys use zero; Channel (including DM) keys use their current epoch.
    thread_epoch bigint NOT NULL CHECK (thread_epoch >= 0),
    machine_id uuid NOT NULL,
    binding_revision bigint NOT NULL CHECK (binding_revision >= 1),
    remote_session_id text,
    remote_thread_id text,
    isolated_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    native_skills_mounted boolean NOT NULL DEFAULT false,
    PRIMARY KEY (organization_id, workspace_id, id),
    FOREIGN KEY (organization_id, workspace_id, machine_id, agent_id)
        REFERENCES agents (organization_id, workspace_id, machine_id, id),
    FOREIGN KEY (organization_id, machine_id) REFERENCES cloud_service_connections (organization_id, machine_id)
);
CREATE UNIQUE INDEX cloud_context_bindings_active_key
    ON cloud_context_bindings (organization_id, workspace_id, scope_kind, scope_id, agent_id, thread_epoch, machine_id, binding_revision)
    WHERE isolated_at IS NULL;

CREATE TABLE cloud_delivery_runs (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    delivery_id uuid NOT NULL,
    attempt_generation bigint NOT NULL CHECK (attempt_generation >= 1),
    machine_id uuid NOT NULL,
    agent_id uuid NOT NULL,
    binding_revision bigint NOT NULL CHECK (binding_revision >= 1),
    claim_generation uuid,
    submission_key text NOT NULL,
    state text NOT NULL,
    remote_session_id text,
    remote_thread_id text,
    remote_run_id text,
    remote_entry_id text,
    stop_requested_at timestamptz,
    stop_confirmed_at timestamptz,
    last_observed_at timestamptz,
    next_poll_at timestamptz,
    worker_lease_until timestamptz,
    worker_lease_token uuid,
    terminal_operation_id uuid,
    last_error text,
    created_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    offer_json jsonb,
    binding_json jsonb,
    auto_approve boolean NOT NULL DEFAULT true,
    context_binding_id uuid,
    submit_input jsonb,
    context_create_started_at timestamptz,
    external_operation text CHECK (external_operation IN ('create', 'submit')),
    approval_ids jsonb,
    stop_attempts integer NOT NULL DEFAULT 0 CHECK (stop_attempts >= 0),
    turn_submit_started_at timestamptz,
    a13n_skill_override jsonb,
    -- Provider stop reconciliation can outlive the originating delivery's retention window.
    PRIMARY KEY (organization_id, workspace_id, delivery_id, attempt_generation),
    FOREIGN KEY (organization_id, workspace_id, machine_id, agent_id)
        REFERENCES agents (organization_id, workspace_id, machine_id, id),
    FOREIGN KEY (organization_id, machine_id) REFERENCES cloud_service_connections (organization_id, machine_id),
    FOREIGN KEY (organization_id, workspace_id, context_binding_id)
        REFERENCES cloud_context_bindings (organization_id, workspace_id, id)
);
CREATE INDEX cloud_delivery_runs_retention ON cloud_delivery_runs
    (GREATEST(updated_at,stop_confirmed_at), delivery_id)
    WHERE stop_confirmed_at IS NOT NULL AND state IN ('succeeded','failed','superseded','stopped');
CREATE INDEX cloud_delivery_runs_context ON cloud_delivery_runs (organization_id, workspace_id, context_binding_id)
    WHERE context_binding_id IS NOT NULL;
CREATE INDEX cloud_context_bindings_retention ON cloud_context_bindings (isolated_at, id)
    WHERE isolated_at IS NOT NULL;
CREATE INDEX cloud_delivery_runs_due ON cloud_delivery_runs (GREATEST(next_poll_at, worker_lease_until))
    WHERE offer_json IS NOT NULL AND state NOT IN ('succeeded', 'failed', 'superseded', 'stopped');
CREATE INDEX cloud_delivery_runs_machine ON cloud_delivery_runs (organization_id, machine_id)
    WHERE stop_confirmed_at IS NULL AND state NOT IN ('succeeded', 'failed', 'superseded', 'stopped');
CREATE INDEX cloud_delivery_runs_active_agent ON cloud_delivery_runs (organization_id, workspace_id, agent_id)
    WHERE stop_requested_at IS NULL AND stop_confirmed_at IS NULL
        AND state NOT IN ('succeeded','failed','superseded','stopped');
CREATE INDEX cloud_delivery_runs_active_context
    ON cloud_delivery_runs (organization_id, workspace_id, context_binding_id)
    WHERE context_binding_id IS NOT NULL AND state NOT IN ('succeeded', 'failed', 'superseded', 'stopped');

CREATE TABLE cloud_webhook_receipts (
    organization_id uuid NOT NULL,
    machine_id uuid NOT NULL,
    webhook_id text NOT NULL,
    event_type text NOT NULL,
    received_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    PRIMARY KEY (organization_id, machine_id, webhook_id),
    FOREIGN KEY (organization_id, machine_id) REFERENCES cloud_service_connections (organization_id, machine_id)
);

CREATE INDEX cloud_webhook_receipts_received_at_idx ON cloud_webhook_receipts (received_at);

CREATE TABLE cloud_skill_mappings (
    organization_id uuid NOT NULL,
    machine_id uuid NOT NULL,
    provider_kind text NOT NULL CHECK (provider_kind IN ('a13n_service', 'anthropic_managed', 'openai_agents')),
    content_digest text NOT NULL,
    remote_id text NOT NULL,
    remote_version text NOT NULL DEFAULT '',
    remote_name text NOT NULL DEFAULT '',
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (organization_id, machine_id, provider_kind, content_digest),
    FOREIGN KEY (organization_id, machine_id) REFERENCES machines (organization_id, id) ON DELETE CASCADE
);
