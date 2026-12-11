-- Additive for existing work and attention. Retire old Core replicas before routing
-- automation writes or deliveries so all replicas understand the new purpose.
ALTER TABLE workspace_events ADD UNIQUE (organization_id, workspace_id, event_id);

ALTER TABLE audit_events DROP CONSTRAINT audit_events_check,
    ADD CONSTRAINT audit_events_actor_check CHECK (
        (operation = 'schedule.circuit_pause' AND workspace_id IS NOT NULL
            AND num_nonnulls(actor_account_id, actor_principal_id) = 0)
        OR (operation <> 'schedule.circuit_pause' AND (
            (workspace_id IS NULL AND actor_account_id IS NOT NULL AND actor_principal_id IS NULL)
            OR (workspace_id IS NOT NULL AND num_nonnulls(actor_account_id, actor_principal_id) = 1)
        ))
    );

CREATE TABLE schedules (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    revision bigint NOT NULL DEFAULT 1 CHECK (revision > 0),
    name text NOT NULL,
    state text NOT NULL CHECK (state IN ('active', 'paused', 'completed', 'deleted')),
    kind text NOT NULL CHECK (kind IN ('once', 'interval', 'cron')),
    once_at timestamptz,
    interval_seconds bigint CHECK (interval_seconds > 0),
    interval_origin timestamptz,
    cron_expr text,
    timezone text NOT NULL,
    prompt text NOT NULL,
    board_id uuid,
    card_id uuid,
    next_run_at timestamptz,
    retry_at timestamptz,
    consecutive_failures integer NOT NULL DEFAULT 0 CHECK (consecutive_failures >= 0),
    failure_limit integer NOT NULL DEFAULT 5 CHECK (failure_limit > 0),
    authorizer_account_id uuid REFERENCES accounts,
    authorizer_principal_id uuid,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    deleted_at timestamptz,
    PRIMARY KEY (organization_id, workspace_id, id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id),
    FOREIGN KEY (organization_id, workspace_id, board_id) REFERENCES boards,
    FOREIGN KEY (organization_id, workspace_id, card_id) REFERENCES cards,
    FOREIGN KEY (organization_id, workspace_id, authorizer_principal_id) REFERENCES principals,
    CHECK (
        (kind = 'once' AND once_at IS NOT NULL AND interval_seconds IS NULL AND interval_origin IS NULL AND cron_expr IS NULL)
        OR (kind = 'interval' AND interval_seconds IS NOT NULL AND interval_origin IS NOT NULL AND once_at IS NULL AND cron_expr IS NULL)
        OR (kind = 'cron' AND cron_expr IS NOT NULL AND once_at IS NULL AND interval_seconds IS NULL AND interval_origin IS NULL)
    ),
    CHECK (NOT (board_id IS NOT NULL AND card_id IS NOT NULL)),
    CHECK ((state = 'active') = (next_run_at IS NOT NULL)),
    CHECK (state = 'active' OR retry_at IS NULL),
    CHECK ((state = 'deleted') = (deleted_at IS NOT NULL)),
    CHECK (state <> 'completed' OR kind = 'once'),
    CHECK (num_nonnulls(authorizer_account_id, authorizer_principal_id) = 1)
);
CREATE INDEX schedules_due_idx ON schedules (COALESCE(retry_at, next_run_at), organization_id, workspace_id, id) WHERE state = 'active';
CREATE INDEX schedules_active_scope_idx ON schedules (organization_id, workspace_id) WHERE state = 'active';

CREATE TABLE schedule_targets (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    schedule_id uuid NOT NULL,
    position integer NOT NULL CHECK (position >= 0),
    agent_id uuid NOT NULL,
    PRIMARY KEY (organization_id, workspace_id, schedule_id, position),
    UNIQUE (organization_id, workspace_id, schedule_id, agent_id),
    FOREIGN KEY (organization_id, workspace_id, schedule_id) REFERENCES schedules,
    FOREIGN KEY (organization_id, workspace_id, agent_id) REFERENCES agents
);

CREATE TABLE event_triggers (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    revision bigint NOT NULL DEFAULT 1 CHECK (revision > 0),
    name text NOT NULL,
    state text NOT NULL CHECK (state IN ('active', 'paused', 'deleted')),
    board_id uuid,
    event_type text NOT NULL,
    to_column_id uuid,
    instructions text NOT NULL,
    authorizer_account_id uuid REFERENCES accounts,
    authorizer_principal_id uuid,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    deleted_at timestamptz,
    PRIMARY KEY (organization_id, workspace_id, id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id),
    FOREIGN KEY (organization_id, workspace_id, board_id) REFERENCES boards,
    FOREIGN KEY (organization_id, workspace_id, board_id, to_column_id) REFERENCES columns,
    FOREIGN KEY (organization_id, workspace_id, authorizer_principal_id) REFERENCES principals,
    CHECK (to_column_id IS NULL OR board_id IS NOT NULL),
    CHECK ((state = 'deleted') = (deleted_at IS NOT NULL)),
    CHECK (num_nonnulls(authorizer_account_id, authorizer_principal_id) = 1)
);
CREATE INDEX event_triggers_active_match_idx ON event_triggers (organization_id, workspace_id, event_type) WHERE state = 'active';

CREATE TABLE trigger_targets (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    trigger_id uuid NOT NULL,
    position integer NOT NULL CHECK (position >= 0),
    agent_id uuid NOT NULL,
    PRIMARY KEY (organization_id, workspace_id, trigger_id, position),
    UNIQUE (organization_id, workspace_id, trigger_id, agent_id),
    FOREIGN KEY (organization_id, workspace_id, trigger_id) REFERENCES event_triggers,
    FOREIGN KEY (organization_id, workspace_id, agent_id) REFERENCES agents
);

CREATE TABLE schedule_runs (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    schedule_id uuid NOT NULL,
    schedule_revision bigint NOT NULL CHECK (schedule_revision > 0),
    scheduled_for timestamptz NOT NULL,
    state text NOT NULL CHECK (state IN ('pending', 'running', 'succeeded', 'failed', 'superseded',
        'skipped_overlap', 'skipped_no_available_target', 'skipped_guard')),
    selected_agent_id uuid,
    prompt text NOT NULL,
    board_id uuid,
    card_id uuid,
    authorizer_account_id uuid REFERENCES accounts,
    authorizer_principal_id uuid,
    correlation_id uuid NOT NULL,
    reason text,
    retry_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    terminal_at timestamptz,
    PRIMARY KEY (organization_id, workspace_id, id),
    UNIQUE (organization_id, workspace_id, schedule_id, scheduled_for),
    FOREIGN KEY (organization_id, workspace_id, schedule_id) REFERENCES schedules,
    FOREIGN KEY (organization_id, workspace_id, selected_agent_id) REFERENCES agents,
    FOREIGN KEY (organization_id, workspace_id, board_id) REFERENCES boards,
    FOREIGN KEY (organization_id, workspace_id, card_id) REFERENCES cards,
    FOREIGN KEY (organization_id, workspace_id, authorizer_principal_id) REFERENCES principals,
    CHECK (num_nonnulls(authorizer_account_id, authorizer_principal_id) = 1),
    CHECK ((state IN ('succeeded', 'failed', 'superseded', 'skipped_overlap', 'skipped_no_available_target',
        'skipped_guard')) = (terminal_at IS NOT NULL))
);
CREATE INDEX schedule_runs_active_idx ON schedule_runs (organization_id, workspace_id, schedule_id)
    WHERE terminal_at IS NULL;
CREATE INDEX schedule_runs_history_idx ON schedule_runs (organization_id, workspace_id, schedule_id, created_at DESC, id DESC);
CREATE INDEX schedule_runs_terminal_idx ON schedule_runs (terminal_at, organization_id, workspace_id, id)
    WHERE terminal_at IS NOT NULL;

CREATE TABLE trigger_runs (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    trigger_id uuid NOT NULL,
    trigger_revision bigint NOT NULL CHECK (trigger_revision > 0),
    source_event_id uuid NOT NULL,
    live_event_id uuid,
    source_event_type text NOT NULL,
    source_event_payload jsonb NOT NULL,
    source_actor_kind text NOT NULL CHECK (source_actor_kind IN ('member', 'agent', 'system')),
    source_actor_account_id uuid REFERENCES accounts,
    source_actor_principal_id uuid,
    state text NOT NULL CHECK (state IN ('pending_selection', 'pending', 'running', 'succeeded', 'failed',
        'superseded', 'skipped_no_available_target', 'skipped_guard')),
    selected_agent_id uuid,
    instructions text NOT NULL,
    board_id uuid,
    card_id uuid,
    authorizer_account_id uuid REFERENCES accounts,
    authorizer_principal_id uuid,
    correlation_id uuid NOT NULL,
    causation_id uuid,
    reason text,
    retry_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    terminal_at timestamptz,
    PRIMARY KEY (organization_id, workspace_id, id),
    UNIQUE (organization_id, workspace_id, trigger_id, trigger_revision, source_event_id),
    FOREIGN KEY (organization_id, workspace_id, live_event_id)
        REFERENCES workspace_events (organization_id, workspace_id, event_id) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY (organization_id, workspace_id, trigger_id) REFERENCES event_triggers,
    FOREIGN KEY (organization_id, workspace_id, selected_agent_id) REFERENCES agents,
    FOREIGN KEY (organization_id, workspace_id, board_id) REFERENCES boards,
    FOREIGN KEY (organization_id, workspace_id, card_id) REFERENCES cards,
    FOREIGN KEY (organization_id, workspace_id, source_actor_principal_id) REFERENCES principals,
    FOREIGN KEY (organization_id, workspace_id, authorizer_principal_id) REFERENCES principals,
    CHECK (num_nonnulls(authorizer_account_id, authorizer_principal_id) = 1),
    CHECK (live_event_id IS NULL OR live_event_id = source_event_id),
    CHECK ((state IN ('succeeded', 'failed', 'superseded', 'skipped_no_available_target', 'skipped_guard'))
        = (terminal_at IS NOT NULL)),
    CHECK (terminal_at IS NULL OR live_event_id IS NULL)
);
CREATE INDEX trigger_runs_selection_idx ON trigger_runs (retry_at, organization_id, workspace_id, id)
    WHERE state = 'pending_selection';
CREATE INDEX trigger_runs_active_idx ON trigger_runs (organization_id, workspace_id, trigger_id)
    WHERE terminal_at IS NULL;
CREATE INDEX trigger_runs_history_idx ON trigger_runs (organization_id, workspace_id, trigger_id, created_at DESC, id DESC);
CREATE INDEX trigger_runs_terminal_idx ON trigger_runs (terminal_at, organization_id, workspace_id, id)
    WHERE terminal_at IS NOT NULL;
CREATE INDEX trigger_runs_live_event_idx ON trigger_runs (organization_id, workspace_id, live_event_id)
    WHERE live_event_id IS NOT NULL;

ALTER TABLE deliveries
    ADD COLUMN schedule_run_id uuid,
    ADD COLUMN trigger_run_id uuid,
    ADD FOREIGN KEY (organization_id, workspace_id, schedule_run_id) REFERENCES schedule_runs,
    ADD FOREIGN KEY (organization_id, workspace_id, trigger_run_id) REFERENCES trigger_runs,
    DROP CONSTRAINT deliveries_purpose_check,
    DROP CONSTRAINT deliveries_input_kind_check,
    DROP CONSTRAINT deliveries_check7,
    ADD CONSTRAINT deliveries_purpose_check CHECK (purpose IN ('work', 'attention', 'automation')),
    ADD CONSTRAINT deliveries_input_kind_check CHECK (input_kind IN ('work', 'explicit_mention', 'ambient', 'dm', 'automation')),
    ADD CONSTRAINT deliveries_automation_input_check CHECK ((purpose = 'automation') = (input_kind = 'automation')),
    ADD CONSTRAINT deliveries_anchor_check CHECK (
        (purpose IN ('work', 'attention') AND num_nonnulls(schedule_run_id, trigger_run_id) = 0 AND (
            (card_id IS NOT NULL AND board_id IS NOT NULL AND channel_id IS NULL AND thread_epoch IS NULL
                AND ((purpose = 'work' AND eligibility_generation IS NOT NULL AND eligibility_generation > 0)
                    OR (purpose = 'attention' AND eligibility_generation IS NULL)))
            OR (channel_id IS NOT NULL AND thread_epoch IS NOT NULL AND thread_epoch > 0 AND purpose = 'attention'
                AND card_id IS NULL AND board_id IS NULL AND eligibility_generation IS NULL)
        ))
        OR (purpose = 'automation' AND num_nonnulls(schedule_run_id, trigger_run_id) = 1
            AND (card_id IS NULL OR board_id IS NOT NULL)
            AND num_nonnulls(channel_id, thread_epoch, eligibility_generation, work_claim_id, retry_of_delivery_id,
                replay_from_seq, replay_to_seq) = 0)
    );
CREATE UNIQUE INDEX deliveries_schedule_run_idx ON deliveries (organization_id, workspace_id, schedule_run_id)
    WHERE schedule_run_id IS NOT NULL;
CREATE UNIQUE INDEX deliveries_trigger_run_idx ON deliveries (organization_id, workspace_id, trigger_run_id)
    WHERE trigger_run_id IS NOT NULL;
