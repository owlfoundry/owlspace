ALTER TABLE organizations
    ADD COLUMN loop_guard_warning_override integer CHECK (loop_guard_warning_override >= 0),
    ADD COLUMN loop_guard_hard_stop_override integer CHECK (loop_guard_hard_stop_override >= 0);
ALTER TABLE workspaces
    ADD COLUMN loop_guard_warning_override integer CHECK (loop_guard_warning_override >= 0),
    ADD COLUMN loop_guard_hard_stop_override integer CHECK (loop_guard_hard_stop_override >= 0);

-- Preserve inserts from the preceding Core during a rolling replacement.
ALTER TABLE blocking_gates
    ADD COLUMN system_opened boolean NOT NULL DEFAULT false,
    DROP CONSTRAINT blocking_gates_check,
    ADD CONSTRAINT blocking_gates_opener_check CHECK (
        num_nonnulls(opener_account_id, opener_principal_id) = (NOT system_opened)::integer
    );
ALTER TABLE card_activity
    DROP CONSTRAINT card_activity_actor_check,
    ADD CONSTRAINT card_activity_actor_check CHECK (
        (principal_kind = 'member' AND num_nonnulls(actor_account_id, actor_principal_id) = 1)
        OR (principal_kind = 'agent' AND actor_account_id IS NULL AND actor_principal_id IS NOT NULL)
        OR (principal_kind = 'system' AND actor_account_id IS NULL AND actor_principal_id IS NULL
            AND operation IN ('archived', 'gate_opened'))
    );

CREATE TABLE deliveries (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    machine_id uuid NOT NULL,
    target_agent_id uuid NOT NULL,
    purpose text NOT NULL CHECK (purpose IN ('work', 'attention')),
    input_kind text NOT NULL CHECK (input_kind IN ('work', 'explicit_mention', 'ambient', 'dm')),
    source_kind text,
    source_id uuid,
    source_revision bigint,
    latest_input_id uuid,
    latest_input_seq bigint,
    actor_kind text NOT NULL CHECK (actor_kind IN ('member', 'agent', 'system')),
    actor_account_id uuid REFERENCES accounts,
    actor_principal_id uuid,
    authorizer_account_id uuid REFERENCES accounts,
    authorizer_principal_id uuid,
    correlation_id uuid NOT NULL,
    causation_id uuid,
    card_id uuid,
    board_id uuid,
    eligibility_generation bigint,
    channel_id uuid,
    thread_epoch bigint,
    route_mode text NOT NULL CHECK (route_mode IN ('project', 'greenfield', 'managed')),
    project_id uuid,
    state text NOT NULL CHECK (state IN ('pending', 'offered', 'receipted', 'claimed', 'parked', 'succeeded', 'failed', 'superseded')),
    attempt_generation bigint NOT NULL DEFAULT 0 CHECK (attempt_generation >= 0),
    offer_epoch bigint,
    first_offered_at timestamptz,
    attempt_lease_until timestamptz,
    retry_at timestamptz,
    claim_by timestamptz,
    receipted_at timestamptz,
    claim_generation uuid,
    lease_until timestamptz,
    work_claim_id uuid,
    claimed_from_seq bigint,
    claimed_to_seq bigint,
    parked_blocker_delivery_id uuid,
    parked_blocker_claim_generation uuid,
    outcome text,
    reason text,
    terminal_operation_id uuid,
    terminal_request_hash bytea,
    terminal_disposition jsonb,
    reserved_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    task_status text,
    task_observed_at timestamptz,
    task_carrier_epoch bigint,
    status_dirty_generation bigint NOT NULL DEFAULT 0 CHECK (status_dirty_generation >= 0),
    status_notified_generation bigint NOT NULL DEFAULT 0 CHECK (status_notified_generation BETWEEN 0 AND status_dirty_generation),
    status_dirty_at timestamptz,
    PRIMARY KEY (organization_id, workspace_id, id),
    FOREIGN KEY (organization_id, workspace_id, machine_id, target_agent_id) REFERENCES agents (organization_id, workspace_id, machine_id, id),
    FOREIGN KEY (organization_id, workspace_id, actor_principal_id) REFERENCES principals,
    FOREIGN KEY (organization_id, workspace_id, authorizer_principal_id) REFERENCES principals,
    FOREIGN KEY (organization_id, workspace_id, card_id) REFERENCES cards,
    FOREIGN KEY (organization_id, workspace_id, board_id) REFERENCES boards,
    FOREIGN KEY (organization_id, workspace_id, channel_id) REFERENCES channels,
    FOREIGN KEY (organization_id, workspace_id, project_id) REFERENCES workspace_projects,
    FOREIGN KEY (organization_id, workspace_id, card_id, work_claim_id) REFERENCES work_claims,
    FOREIGN KEY (organization_id, workspace_id, parked_blocker_delivery_id) REFERENCES deliveries,
    CHECK (
        (actor_kind = 'member' AND num_nonnulls(actor_account_id, actor_principal_id) = 1)
        OR (actor_kind = 'agent' AND actor_account_id IS NULL AND actor_principal_id IS NOT NULL)
        OR (actor_kind = 'system' AND actor_account_id IS NULL AND actor_principal_id IS NULL)
    ),
    CHECK (num_nonnulls(authorizer_account_id, authorizer_principal_id) = 1),
    CHECK ((source_kind IS NULL) = (source_id IS NULL) AND (source_kind IS NOT NULL OR source_revision IS NULL)),
    CHECK ((purpose = 'work') = (input_kind = 'work')),
    CHECK (input_kind <> 'ambient' OR card_id IS NOT NULL),
    CHECK (input_kind <> 'dm' OR channel_id IS NOT NULL),
    CHECK (
        (card_id IS NOT NULL AND board_id IS NOT NULL AND channel_id IS NULL AND thread_epoch IS NULL
            AND ((purpose = 'work' AND eligibility_generation IS NOT NULL AND eligibility_generation > 0)
                OR (purpose = 'attention' AND eligibility_generation IS NULL)))
        OR (channel_id IS NOT NULL AND thread_epoch IS NOT NULL AND thread_epoch > 0 AND purpose = 'attention'
            AND card_id IS NULL AND board_id IS NULL AND eligibility_generation IS NULL)
    ),
    CHECK ((route_mode = 'project') = (project_id IS NOT NULL)),
    CHECK (work_claim_id IS NULL OR purpose = 'work'),
    CHECK (state <> 'parked' OR (
        purpose = 'attention' AND parked_blocker_delivery_id IS NOT NULL AND parked_blocker_claim_generation IS NOT NULL
        AND num_nonnulls(retry_at, claim_by, attempt_lease_until, lease_until) = 0
    )),
    CHECK (state NOT IN ('succeeded', 'failed', 'superseded') OR
        num_nonnulls(retry_at, claim_by, attempt_lease_until, lease_until) = 0)
);
CREATE UNIQUE INDEX deliveries_terminal_op_idx ON deliveries
    (organization_id, workspace_id, target_agent_id, terminal_operation_id)
    WHERE terminal_operation_id IS NOT NULL;
CREATE UNIQUE INDEX deliveries_source_idx ON deliveries
    (organization_id, workspace_id, purpose, source_kind, source_id, source_revision, target_agent_id)
    NULLS NOT DISTINCT WHERE source_kind IS NOT NULL;
CREATE UNIQUE INDEX deliveries_live_work_idx ON deliveries (organization_id, workspace_id, card_id, eligibility_generation)
    WHERE purpose = 'work' AND state IN ('pending', 'offered', 'receipted', 'claimed');
CREATE UNIQUE INDEX deliveries_unoffered_ambient_idx ON deliveries (organization_id, workspace_id, card_id, target_agent_id)
    WHERE input_kind = 'ambient' AND state = 'pending' AND attempt_generation = 0;
CREATE UNIQUE INDEX deliveries_unoffered_dm_idx ON deliveries (organization_id, workspace_id, channel_id, target_agent_id, thread_epoch)
    WHERE input_kind = 'dm' AND state = 'pending' AND attempt_generation = 0;
CREATE INDEX deliveries_card_live_idx ON deliveries (organization_id, workspace_id, card_id)
    WHERE card_id IS NOT NULL AND state IN ('pending', 'offered', 'receipted', 'claimed', 'parked');
CREATE INDEX deliveries_channel_live_idx ON deliveries (organization_id, workspace_id, channel_id)
    WHERE channel_id IS NOT NULL AND state IN ('pending', 'offered', 'receipted', 'claimed', 'parked');
CREATE INDEX deliveries_reservations_idx ON deliveries (organization_id, workspace_id, reserved_at);
CREATE INDEX deliveries_agent_reservations_idx ON deliveries (organization_id, workspace_id, target_agent_id, reserved_at);
CREATE INDEX deliveries_pending_due_idx ON deliveries (retry_at, organization_id, workspace_id, id) WHERE state = 'pending';
CREATE INDEX deliveries_claim_by_idx ON deliveries (claim_by, organization_id, workspace_id, id) WHERE state IN ('offered', 'receipted');
CREATE INDEX deliveries_lease_due_idx ON deliveries (lease_until, organization_id, workspace_id, id) WHERE state = 'claimed';
CREATE INDEX deliveries_dirty_status_idx ON deliveries (status_dirty_at, organization_id, workspace_id, id)
    WHERE status_dirty_generation > status_notified_generation;

CREATE TABLE guard_counters (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    card_id uuid,
    channel_id uuid,
    consecutive bigint NOT NULL DEFAULT 0 CHECK (consecutive >= 0),
    paused boolean NOT NULL DEFAULT false,
    warning_emitted boolean NOT NULL DEFAULT false,
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (organization_id, workspace_id, id),
    FOREIGN KEY (organization_id, workspace_id, card_id) REFERENCES cards,
    FOREIGN KEY (organization_id, workspace_id, channel_id) REFERENCES channels,
    CHECK (num_nonnulls(card_id, channel_id) = 1)
);
CREATE UNIQUE INDEX guard_counters_card_idx ON guard_counters (organization_id, workspace_id, card_id) WHERE card_id IS NOT NULL;
CREATE UNIQUE INDEX guard_counters_channel_idx ON guard_counters (organization_id, workspace_id, channel_id) WHERE channel_id IS NOT NULL;
