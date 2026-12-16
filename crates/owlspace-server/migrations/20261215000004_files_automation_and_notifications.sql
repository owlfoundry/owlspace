-- OwlSpace Core: replay, files, automation, deliveries, and notifications (PostgreSQL 17).

CREATE TABLE workspace_event_heads (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    last_seq bigint NOT NULL DEFAULT 0 CHECK (last_seq >= 0),
    pruned_before_seq bigint NOT NULL DEFAULT 0 CHECK (pruned_before_seq >= 0 AND pruned_before_seq <= last_seq),
    PRIMARY KEY (organization_id, workspace_id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id) ON DELETE CASCADE
);

CREATE TABLE workspace_events (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    seq bigint NOT NULL CHECK (seq > 0),
    event_id uuid NOT NULL,
    event_type text NOT NULL CHECK (event_type <> ''),
    resource_kind text NOT NULL CHECK (resource_kind <> ''),
    resource_id uuid NOT NULL,
    resource_revision bigint,
    actor_kind text NOT NULL CHECK (actor_kind <> ''),
    actor_id uuid,
    -- Historical correlation survives independent audit retention.
    audit_event_id uuid,
    correlation_id uuid,
    causation_id uuid,
    payload jsonb NOT NULL,
    occurred_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    expires_at timestamptz NOT NULL CHECK (expires_at > occurred_at),
    PRIMARY KEY (organization_id, workspace_id, seq),
    UNIQUE (event_id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id) ON DELETE CASCADE,
    UNIQUE (organization_id, workspace_id, event_id)
);
CREATE INDEX workspace_events_automation_resource_idx
    ON workspace_events (organization_id, workspace_id, resource_kind, resource_id)
    WHERE resource_kind IN ('schedule_run', 'trigger_run');

CREATE TABLE workspace_usage (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    space_files_bytes bigint NOT NULL DEFAULT 0 CHECK (space_files_bytes >= 0),
    space_files_reserved_bytes bigint NOT NULL DEFAULT 0 CHECK (space_files_reserved_bytes >= 0),
    chat_files_bytes bigint NOT NULL DEFAULT 0 CHECK (chat_files_bytes >= 0),
    chat_files_reserved_bytes bigint NOT NULL DEFAULT 0 CHECK (chat_files_reserved_bytes >= 0),
    PRIMARY KEY (organization_id, workspace_id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id) ON DELETE CASCADE
);

CREATE TABLE space_paths (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    path_id uuid NOT NULL,
    canonical_path text NOT NULL,
    revision bigint NOT NULL DEFAULT 0 CHECK (revision >= 0),
    current_version_id uuid,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (organization_id, workspace_id, path_id),
    UNIQUE (organization_id, workspace_id, canonical_path),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id) ON DELETE CASCADE
);

CREATE TABLE space_file_versions (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    path_id uuid NOT NULL,
    version_id uuid NOT NULL,
    storage_key text NOT NULL UNIQUE,
    size_bytes bigint NOT NULL CHECK (size_bytes >= 0),
    sha256 text NOT NULL CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    content_type text NOT NULL,
    created_by_account_id uuid REFERENCES accounts (id),
    created_by_principal_id uuid,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    retirement_requested_at timestamptz,
    deleted_at timestamptz,
    read_pinned_until timestamptz,
    PRIMARY KEY (organization_id, workspace_id, path_id, version_id),
    FOREIGN KEY (organization_id, workspace_id, path_id) REFERENCES space_paths ON DELETE CASCADE,
    FOREIGN KEY (organization_id, workspace_id, created_by_principal_id) REFERENCES principals,
    CHECK (created_by_account_id IS NOT NULL OR created_by_principal_id IS NOT NULL)
);

ALTER TABLE space_paths ADD CONSTRAINT space_paths_current_version_fk
    FOREIGN KEY (organization_id, workspace_id, path_id, current_version_id)
    REFERENCES space_file_versions (organization_id, workspace_id, path_id, version_id);

CREATE TABLE card_artifacts (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    card_id uuid NOT NULL,
    id uuid NOT NULL,
    path_id uuid,
    version_id uuid,
    url text,
    title text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (organization_id, workspace_id, card_id, id),
    FOREIGN KEY (organization_id, workspace_id, card_id) REFERENCES cards,
    FOREIGN KEY (organization_id, workspace_id, path_id, version_id) REFERENCES space_file_versions,
    CHECK ((path_id IS NOT NULL AND version_id IS NOT NULL AND url IS NULL)
        OR (path_id IS NULL AND version_id IS NULL AND url IS NOT NULL AND url ~ '^https://[^/?#[:space:][:cntrl:]]+[^[:space:][:cntrl:]]*$'))
);
CREATE INDEX card_artifacts_version_idx ON card_artifacts (organization_id, workspace_id, path_id, version_id) WHERE version_id IS NOT NULL;

CREATE TABLE upload_intents (
    intent_id uuid PRIMARY KEY,
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    pool text NOT NULL CHECK (pool IN ('space_files', 'chat_files')),
    actor_account_id uuid REFERENCES accounts (id),
    actor_principal_id uuid,
    operation_id text NOT NULL,
    owner_operation_id text,
    canonical_path text,
    expected_revision bigint CHECK (expected_revision >= 0),
    content_type text NOT NULL,
    declared_size_bytes bigint NOT NULL CHECK (declared_size_bytes >= 0),
    declared_sha256 text NOT NULL CHECK (declared_sha256 ~ '^[0-9a-f]{64}$'),
    stage_key text NOT NULL UNIQUE,
    local_stage_reserved boolean NOT NULL DEFAULT false,
    local_copy_reserved boolean NOT NULL DEFAULT false,
    candidate_key text UNIQUE,
    status text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'publishing', 'completed', 'cancelled', 'expired', 'failed')),
    claim_generation bigint NOT NULL DEFAULT 0 CHECK (claim_generation >= 0),
    expires_at timestamptz NOT NULL,
    admitted_at timestamptz,
    result_version_id uuid,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id) ON DELETE CASCADE,
    FOREIGN KEY (organization_id, workspace_id, actor_principal_id) REFERENCES principals,
    CHECK (num_nonnulls(actor_account_id, actor_principal_id) = 1),
    CHECK ((pool = 'space_files' AND canonical_path IS NOT NULL AND expected_revision IS NOT NULL AND owner_operation_id IS NULL)
        OR (pool = 'chat_files' AND canonical_path IS NULL AND expected_revision IS NULL AND owner_operation_id IS NOT NULL))
);
CREATE INDEX upload_intents_local_staging ON upload_intents (organization_id)
    INCLUDE (declared_size_bytes, local_stage_reserved, local_copy_reserved)
    WHERE local_stage_reserved OR local_copy_reserved;
CREATE INDEX upload_intents_expiry ON upload_intents (expires_at, organization_id, workspace_id, intent_id)
    WHERE status IN ('pending', 'publishing');
CREATE INDEX upload_intents_workspace ON upload_intents (organization_id, workspace_id, pool, created_at);
CREATE INDEX upload_intents_chat_account_window_idx
    ON upload_intents (organization_id, actor_account_id, admitted_at DESC)
    WHERE pool = 'chat_files' AND actor_account_id IS NOT NULL AND admitted_at IS NOT NULL;
CREATE INDEX upload_intents_chat_principal_window_idx
    ON upload_intents (organization_id, actor_principal_id, admitted_at DESC)
    WHERE pool = 'chat_files' AND actor_principal_id IS NOT NULL AND admitted_at IS NOT NULL;
CREATE UNIQUE INDEX upload_intents_operation ON upload_intents
    (organization_id, workspace_id, pool, actor_account_id, actor_principal_id, operation_id) NULLS NOT DISTINCT;

CREATE TABLE blob_gc_jobs (
    storage_key text PRIMARY KEY,
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    not_before timestamptz NOT NULL,
    lease_until timestamptz,
    recheck_at timestamptz,
    attempts integer NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    last_error text,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id) ON DELETE CASCADE
);
CREATE INDEX blob_gc_jobs_scope ON blob_gc_jobs (organization_id, workspace_id);
CREATE INDEX blob_gc_jobs_due ON blob_gc_jobs ((GREATEST(not_before, lease_until)), organization_id, workspace_id, id);

CREATE TABLE attachments (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    comment_id uuid,
    storage_key text NOT NULL UNIQUE,
    size_bytes bigint NOT NULL CHECK (size_bytes >= 0),
    sha256 text NOT NULL CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    content_type text NOT NULL,
    filename text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    deleted_at timestamptz,
    message_id uuid,
    PRIMARY KEY (organization_id, workspace_id, id),
    FOREIGN KEY (organization_id, workspace_id, comment_id) REFERENCES card_comments,
    CONSTRAINT attachments_message_fk
    FOREIGN KEY (organization_id, workspace_id, message_id) REFERENCES channel_messages,
    CONSTRAINT attachments_owner_xor CHECK (num_nonnulls(comment_id, message_id) = 1)
);
CREATE INDEX attachments_comment_idx ON attachments (organization_id, workspace_id, comment_id);
CREATE INDEX attachments_message_idx ON attachments (organization_id, workspace_id, message_id) WHERE message_id IS NOT NULL;
CREATE INDEX attachments_workspace_history_idx
    ON attachments (organization_id, workspace_id, created_at DESC, id DESC);
CREATE INDEX attachments_org_fifo_idx ON attachments (organization_id, created_at, id, workspace_id) WHERE deleted_at IS NULL;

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
CREATE INDEX trigger_runs_selection_idx ON trigger_runs (COALESCE(retry_at, created_at), organization_id, workspace_id, id)
    WHERE state = 'pending_selection';
CREATE INDEX trigger_runs_active_idx ON trigger_runs (organization_id, workspace_id, trigger_id)
    WHERE terminal_at IS NULL;
CREATE INDEX trigger_runs_history_idx ON trigger_runs (organization_id, workspace_id, trigger_id, created_at DESC, id DESC);
CREATE INDEX trigger_runs_terminal_idx ON trigger_runs (terminal_at, organization_id, workspace_id, id)
    WHERE terminal_at IS NOT NULL;
CREATE INDEX trigger_runs_live_event_idx ON trigger_runs (organization_id, workspace_id, live_event_id)
    WHERE live_event_id IS NOT NULL;

CREATE TABLE deliveries (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    machine_id uuid NOT NULL,
    target_agent_id uuid NOT NULL,
    purpose text NOT NULL CHECK (purpose IN ('work', 'attention', 'automation')),
    input_kind text NOT NULL CHECK (input_kind IN ('work', 'explicit_mention', 'ambient', 'dm', 'automation')),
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
    route_resolution text NULL CHECK (route_resolution = 'greenfield_fallback'),
    project_id uuid,
    state text NOT NULL CHECK (state IN ('pending', 'offered', 'receipted', 'claimed', 'parked', 'succeeded', 'failed', 'superseded')),
    attempt_generation bigint NOT NULL DEFAULT 0 CHECK (attempt_generation >= 0),
    offer_epoch bigint,
    first_offered_at timestamptz,
    pending_since timestamptz NOT NULL DEFAULT clock_timestamp(),
    attempt_lease_until timestamptz,
    retry_at timestamptz,
    claim_by timestamptz,
    receipted_at timestamptz,
    claim_generation uuid,
    lease_until timestamptz,
    dispatch_due_at timestamptz GENERATED ALWAYS AS (
        CASE state
            WHEN 'pending' THEN LEAST(retry_at, claim_by)
            WHEN 'offered' THEN LEAST(claim_by, attempt_lease_until, retry_at)
            WHEN 'receipted' THEN claim_by
            WHEN 'claimed' THEN lease_until
        END
    ) STORED,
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
    retry_of_delivery_id uuid,
    replay_from_seq bigint,
    replay_to_seq bigint,
    failure_channel_seq bigint,
    schedule_run_id uuid,
    trigger_run_id uuid,
    PRIMARY KEY (organization_id, workspace_id, id),
    FOREIGN KEY (organization_id, workspace_id, machine_id, target_agent_id) REFERENCES agents (organization_id, workspace_id, machine_id, id),
    FOREIGN KEY (organization_id, workspace_id, actor_principal_id) REFERENCES principals,
    FOREIGN KEY (organization_id, workspace_id, authorizer_principal_id) REFERENCES principals,
    FOREIGN KEY (organization_id, workspace_id, card_id) REFERENCES cards,
    FOREIGN KEY (organization_id, workspace_id, board_id) REFERENCES boards,
    FOREIGN KEY (organization_id, workspace_id, channel_id) REFERENCES channels,
    FOREIGN KEY (organization_id, workspace_id, project_id) REFERENCES workspace_projects,
    FOREIGN KEY (organization_id, workspace_id, card_id, work_claim_id) REFERENCES work_claims,
    -- Live blocker and retry references are protected by the Workspace fence.
    -- Terminal history keeps original identifiers after the referenced rows expire.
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
    CONSTRAINT deliveries_check8 CHECK ((route_mode = 'project') = (project_id IS NOT NULL)),
    CONSTRAINT deliveries_check9 CHECK (work_claim_id IS NULL OR purpose = 'work'),
    CONSTRAINT deliveries_check10 CHECK (state <> 'parked' OR (
        purpose = 'attention' AND parked_blocker_delivery_id IS NOT NULL AND parked_blocker_claim_generation IS NOT NULL
        AND num_nonnulls(retry_at, claim_by, attempt_lease_until, lease_until) = 0
    )),
    CONSTRAINT deliveries_check11 CHECK (state NOT IN ('succeeded', 'failed', 'superseded') OR
        num_nonnulls(retry_at, claim_by, attempt_lease_until, lease_until) = 0),
    CONSTRAINT deliveries_replay_pair_check CHECK ((replay_from_seq IS NULL) = (replay_to_seq IS NULL)),
    CONSTRAINT deliveries_replay_range_check CHECK (replay_from_seq IS NULL OR (
        channel_id IS NOT NULL AND retry_of_delivery_id IS NOT NULL AND replay_from_seq >= 0 AND replay_from_seq <= replay_to_seq
    )),
    CONSTRAINT deliveries_failure_channel_seq_check CHECK (
        (failure_channel_seq IS NOT NULL) = (channel_id IS NOT NULL AND state = 'failed')
        AND (failure_channel_seq IS NULL OR failure_channel_seq >= 0)
    ),
    FOREIGN KEY (organization_id, workspace_id, schedule_run_id) REFERENCES schedule_runs,
    FOREIGN KEY (organization_id, workspace_id, trigger_run_id) REFERENCES trigger_runs,
    CONSTRAINT deliveries_automation_input_check CHECK ((purpose = 'automation') = (input_kind = 'automation')),
    CONSTRAINT deliveries_anchor_check CHECK (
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
    )
);
CREATE INDEX deliveries_terminal_age ON deliveries (updated_at, id)
    WHERE purpose IN ('work','attention') AND state IN ('succeeded','failed','superseded');
CREATE INDEX deliveries_terminal_anchor ON deliveries
    (organization_id, workspace_id, (COALESCE(card_id,channel_id)), target_agent_id, reserved_at DESC, id DESC)
    WHERE purpose IN ('work','attention') AND state IN ('succeeded','failed','superseded');
CREATE UNIQUE INDEX deliveries_terminal_op_idx ON deliveries
    (organization_id, workspace_id, target_agent_id, terminal_operation_id)
    WHERE terminal_operation_id IS NOT NULL;
CREATE UNIQUE INDEX deliveries_live_work_idx ON deliveries (organization_id, workspace_id, card_id, eligibility_generation)
    WHERE purpose = 'work' AND state IN ('pending', 'offered', 'receipted', 'claimed');
CREATE UNIQUE INDEX deliveries_unoffered_ambient_idx ON deliveries (organization_id, workspace_id, card_id, target_agent_id)
    WHERE input_kind = 'ambient' AND state = 'pending' AND attempt_generation = 0;
CREATE INDEX deliveries_latest_work_idx ON deliveries (organization_id, workspace_id, card_id, reserved_at DESC, id DESC)
    WHERE purpose = 'work';
CREATE INDEX deliveries_card_work_claim_idx ON deliveries (organization_id, workspace_id, card_id, work_claim_id)
    WHERE work_claim_id IS NOT NULL;
CREATE INDEX deliveries_carrier_retry_idx ON deliveries (organization_id, workspace_id, machine_id)
    WHERE state IN ('pending', 'offered') AND attempt_lease_until IS NULL;
CREATE INDEX deliveries_mention_outcome_idx
    ON deliveries (organization_id, workspace_id, source_kind, source_id, target_agent_id, reserved_at DESC, id DESC)
    WHERE purpose = 'attention' AND input_kind = 'explicit_mention';
CREATE INDEX deliveries_card_live_idx ON deliveries (organization_id, workspace_id, card_id)
    WHERE card_id IS NOT NULL AND state IN ('pending', 'offered', 'receipted', 'claimed', 'parked');
CREATE INDEX deliveries_channel_live_idx ON deliveries (organization_id, workspace_id, channel_id)
    WHERE channel_id IS NOT NULL AND state IN ('pending', 'offered', 'receipted', 'claimed', 'parked');
CREATE INDEX deliveries_reservations_idx ON deliveries (organization_id, workspace_id, reserved_at);
CREATE INDEX deliveries_agent_reservations_idx ON deliveries (organization_id, workspace_id, target_agent_id, reserved_at);
CREATE INDEX deliveries_dispatch_due_idx
    ON deliveries (dispatch_due_at, organization_id, workspace_id, id) WHERE dispatch_due_at IS NOT NULL;
CREATE INDEX deliveries_parked_blocker_idx
    ON deliveries (organization_id, workspace_id, parked_blocker_delivery_id)
    WHERE parked_blocker_delivery_id IS NOT NULL;
CREATE INDEX deliveries_dirty_status_idx ON deliveries (status_dirty_at, organization_id, workspace_id, id)
    WHERE status_dirty_generation > status_notified_generation;
CREATE UNIQUE INDEX deliveries_retry_parent_idx ON deliveries (organization_id, workspace_id, retry_of_delivery_id)
    WHERE retry_of_delivery_id IS NOT NULL;
CREATE UNIQUE INDEX deliveries_source_idx ON deliveries
    (organization_id, workspace_id, purpose, source_kind, source_id, source_revision, target_agent_id)
    NULLS NOT DISTINCT WHERE source_kind IS NOT NULL AND retry_of_delivery_id IS NULL;
CREATE UNIQUE INDEX deliveries_unoffered_dm_idx ON deliveries
    (organization_id, workspace_id, channel_id, target_agent_id, thread_epoch)
    WHERE input_kind = 'dm' AND state = 'pending' AND attempt_generation = 0 AND retry_of_delivery_id IS NULL;
CREATE INDEX deliveries_channel_activity_idx ON deliveries
    (organization_id, workspace_id, channel_id, thread_epoch, target_agent_id, reserved_at DESC, id DESC)
    WHERE channel_id IS NOT NULL;
CREATE UNIQUE INDEX deliveries_schedule_run_idx ON deliveries (organization_id, workspace_id, schedule_run_id)
    WHERE schedule_run_id IS NOT NULL;
CREATE UNIQUE INDEX deliveries_trigger_run_idx ON deliveries (organization_id, workspace_id, trigger_run_id)
    WHERE trigger_run_id IS NOT NULL;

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

CREATE TABLE notifications (
    id uuid PRIMARY KEY,
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    recipient_account_id uuid NOT NULL,
    category text NOT NULL CHECK (category IN ('needs_action', 'mention', 'system', 'update')),
    reason text NOT NULL CHECK (reason <> ''),
    anchor_kind text NOT NULL CHECK (anchor_kind <> ''),
    anchor_id uuid NOT NULL,
    source_kind text NOT NULL CHECK (source_kind <> ''),
    source_id uuid NOT NULL,
    gate_id uuid,
    message_id uuid,
    comment_id uuid,
    resolved_at timestamptz,
    title text CHECK (title IS NULL OR char_length(title) <= 200),
    body text CHECK (body IS NULL OR char_length(body) <= 4000),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    read_at timestamptz,
    archived_at timestamptz,
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id) ON DELETE CASCADE,
    FOREIGN KEY (recipient_account_id) REFERENCES accounts (id) ON DELETE CASCADE,
    CHECK (gate_id IS NULL OR category = 'needs_action'),
    CHECK (resolved_at IS NULL OR gate_id IS NOT NULL),
    CHECK (num_nonnulls(message_id, comment_id) <= 1),
    CONSTRAINT notifications_gate_fk
    FOREIGN KEY (organization_id, workspace_id, gate_id) REFERENCES blocking_gates
);
CREATE INDEX notifications_recipient_anchor_idx
    ON notifications (organization_id, workspace_id, recipient_account_id, anchor_kind, anchor_id, created_at DESC, id DESC);
CREATE INDEX notifications_active_idx ON notifications (organization_id, workspace_id, recipient_account_id, archived_at, read_at);
CREATE INDEX notifications_open_anchor_idx
    ON notifications (organization_id, workspace_id, anchor_kind, anchor_id) WHERE archived_at IS NULL;
CREATE INDEX notifications_open_source_idx
    ON notifications (organization_id, workspace_id, source_kind, source_id)
    WHERE archived_at IS NULL AND source_id IS NOT NULL;
CREATE INDEX notifications_archive_gc_idx
    ON notifications (archived_at, id)
    WHERE archived_at IS NOT NULL AND (gate_id IS NULL OR resolved_at IS NOT NULL);
CREATE UNIQUE INDEX notifications_automatic_dedup_idx
    ON notifications (organization_id, workspace_id, source_kind, source_id, recipient_account_id)
    WHERE gate_id IS NULL;
CREATE UNIQUE INDEX notifications_gate_dedup_idx
    ON notifications (organization_id, workspace_id, gate_id, recipient_account_id)
    WHERE gate_id IS NOT NULL;

CREATE TABLE notification_preferences (
    account_id uuid PRIMARY KEY REFERENCES accounts (id) ON DELETE CASCADE,
    push_needs_action boolean NOT NULL DEFAULT true,
    push_mention boolean NOT NULL DEFAULT true,
    push_system boolean NOT NULL DEFAULT false,
    push_update boolean NOT NULL DEFAULT false,
    appear_offline boolean NOT NULL DEFAULT false
);

CREATE TABLE push_subscriptions (
    id uuid PRIMARY KEY,
    account_id uuid NOT NULL,
    session_id uuid NOT NULL,
    endpoint text NOT NULL UNIQUE CHECK (octet_length(endpoint) BETWEEN 1 AND 2048),
    p256dh bytea NOT NULL CHECK (octet_length(p256dh) = 65 AND get_byte(p256dh, 0) = 4),
    auth_secret bytea NOT NULL CHECK (octet_length(auth_secret) = 16),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (account_id, id),
    FOREIGN KEY (account_id, session_id) REFERENCES bff_sessions (account_id, id) ON DELETE CASCADE
);
CREATE INDEX push_subscriptions_session_idx ON push_subscriptions (account_id, session_id);

CREATE TABLE outbound_webhooks (
    id uuid PRIMARY KEY,
    organization_id uuid NOT NULL REFERENCES organizations (id),
    workspace_id uuid,
    url text NOT NULL CHECK (octet_length(url) BETWEEN 1 AND 2048),
    signing_secret_envelope bytea NOT NULL CHECK (octet_length(signing_secret_envelope) = 61),
    enabled boolean NOT NULL DEFAULT true,
    event_types text[] NOT NULL CHECK (
        cardinality(event_types) BETWEEN 1 AND 5
        AND array_position(event_types, NULL::text) IS NULL
        AND event_types <@ ARRAY['card.created', 'card.moved', 'card.commented', 'card.comment_updated', 'card.comment_deleted']::text[]
    ),
    revision bigint NOT NULL DEFAULT 1 CHECK (revision > 0),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    scope_key uuid[] GENERATED ALWAYS AS (
        CASE WHEN workspace_id IS NULL THEN ARRAY[organization_id] ELSE ARRAY[organization_id, workspace_id] END
    ) STORED,
    UNIQUE (id, scope_key),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id)
);
CREATE INDEX outbound_webhooks_enabled_idx ON outbound_webhooks (organization_id, workspace_id, id) WHERE enabled;

CREATE TABLE notification_deliveries (
    id uuid PRIMARY KEY,
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('push', 'webhook')),
    state text NOT NULL CHECK (state IN ('pending', 'sending', 'succeeded', 'failed', 'skipped')),
    attempt_count smallint NOT NULL DEFAULT 0 CHECK (attempt_count BETWEEN 0 AND 5),
    attempt_token uuid,
    lease_until timestamptz,
    retry_at timestamptz,
    finished_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    last_http_status smallint CHECK (last_http_status BETWEEN 100 AND 599),
    outcome_code text CHECK (outcome_code IN ('delivered', 'skipped_ineligible', 'subscription_gone', 'http_rejected', 'retries_exhausted', 'attempt_outcome_unknown', 'encryption_error', 'url_rejected')),
    account_id uuid,
    subscription_id uuid,
    anchor_kind text,
    anchor_id uuid,
    category text CHECK (category IN ('needs_action', 'mention', 'system', 'update')),
    wanted_generation bigint CHECK (wanted_generation >= 1),
    claimed_generation bigint CHECK (claimed_generation >= 0),
    webhook_id uuid,
    webhook_scope_key uuid[],
    event_id uuid,
    live_event_id uuid,
    event_type text,
    raw_body bytea CHECK (octet_length(raw_body) BETWEEN 1 AND 4096),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id),
    FOREIGN KEY (account_id, subscription_id) REFERENCES push_subscriptions (account_id, id) ON DELETE CASCADE,
    FOREIGN KEY (webhook_id, webhook_scope_key) REFERENCES outbound_webhooks (id, scope_key) ON DELETE CASCADE,
    FOREIGN KEY (organization_id, workspace_id, live_event_id)
        REFERENCES workspace_events (organization_id, workspace_id, event_id) ON DELETE SET NULL (live_event_id),
    CHECK (live_event_id IS NULL OR live_event_id = event_id),
    CHECK (webhook_scope_key IS NULL OR webhook_scope_key = ARRAY[organization_id] OR webhook_scope_key = ARRAY[organization_id, workspace_id]),
    CHECK (
        (state = 'pending' AND retry_at IS NOT NULL AND lease_until IS NULL AND attempt_token IS NULL AND finished_at IS NULL)
        OR (state = 'sending' AND retry_at IS NULL AND lease_until IS NOT NULL AND attempt_token IS NOT NULL AND attempt_count >= 1 AND finished_at IS NULL)
        OR (state IN ('succeeded', 'failed', 'skipped') AND retry_at IS NULL AND lease_until IS NULL AND attempt_token IS NULL AND finished_at IS NOT NULL)
    ),
    CHECK (
        (kind = 'push' AND account_id IS NOT NULL AND subscription_id IS NOT NULL AND anchor_kind IS NOT NULL
         AND anchor_id IS NOT NULL AND category IS NOT NULL AND wanted_generation IS NOT NULL
         AND (state <> 'sending' OR claimed_generation IS NOT NULL)
         AND webhook_id IS NULL AND webhook_scope_key IS NULL AND event_id IS NULL AND live_event_id IS NULL AND event_type IS NULL AND raw_body IS NULL)
        OR
        (kind = 'webhook' AND webhook_id IS NOT NULL AND webhook_scope_key IS NOT NULL AND event_id IS NOT NULL
         AND event_type IS NOT NULL AND raw_body IS NOT NULL AND account_id IS NULL AND subscription_id IS NULL
         AND anchor_kind IS NULL AND anchor_id IS NULL AND category IS NULL AND wanted_generation IS NULL AND claimed_generation IS NULL)
    )
);
CREATE UNIQUE INDEX notification_deliveries_webhook_event_idx
    ON notification_deliveries (webhook_id, event_id) WHERE kind = 'webhook';
CREATE UNIQUE INDEX notification_deliveries_push_active_idx
    ON notification_deliveries (account_id, subscription_id, organization_id, workspace_id, anchor_kind, anchor_id)
    WHERE kind = 'push' AND state IN ('pending', 'sending');
CREATE INDEX notification_deliveries_pending_due_idx
    ON notification_deliveries (retry_at, organization_id, workspace_id, id) WHERE state = 'pending';
CREATE INDEX notification_deliveries_sending_due_idx
    ON notification_deliveries (lease_until, organization_id, workspace_id, id) WHERE state = 'sending';
CREATE INDEX notification_deliveries_finished_idx
    ON notification_deliveries (finished_at, id) WHERE finished_at IS NOT NULL;
CREATE INDEX notification_deliveries_webhook_history_idx
    ON notification_deliveries (webhook_id, created_at DESC, id DESC) WHERE kind = 'webhook';

CREATE INDEX notification_deliveries_live_event_idx
    ON notification_deliveries (organization_id, workspace_id, live_event_id) WHERE live_event_id IS NOT NULL;
CREATE INDEX notification_deliveries_subscription_idx
    ON notification_deliveries (account_id, subscription_id) WHERE subscription_id IS NOT NULL;

CREATE TABLE file_maintenance_cursor (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    needs_revisit boolean NOT NULL DEFAULT false,
    needs_retry boolean NOT NULL DEFAULT false
);

INSERT INTO file_maintenance_cursor (organization_id, workspace_id)
    VALUES ('00000000-0000-0000-0000-000000000000', '00000000-0000-0000-0000-000000000000');

CREATE TABLE maintenance_pass (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    cutoff_at timestamptz,
    next_kind smallint NOT NULL DEFAULT 0,
    remaining_kinds integer NOT NULL DEFAULT 0,
    next_extension integer NOT NULL DEFAULT 0 CHECK (next_extension >= 0),
    ready_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    next_start_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    window_seconds double precision NOT NULL DEFAULT 21600 CHECK (window_seconds > 0),
    lease_token uuid,
    lease_until timestamptz,
    replay_organization_id uuid,
    replay_workspace_id uuid,
    archive_completed_at timestamptz,
    archive_organization_id uuid,
    archive_workspace_id uuid,
    archive_card_id uuid,
    archive_revisit boolean NOT NULL DEFAULT false,
    audit_cursor jsonb NOT NULL DEFAULT '{"after":null,"revisit":false}',
    automation_cursor jsonb NOT NULL DEFAULT '{"after":null,"revisit":false}',
    CHECK ((lease_token IS NULL) = (lease_until IS NULL)),
    CHECK ((replay_organization_id IS NULL) = (replay_workspace_id IS NULL))
);

INSERT INTO maintenance_pass DEFAULT VALUES;

-- A non-authoritative fairness hint. A deleted or rescheduled cursor item remains a valid key.
CREATE TABLE due_scan_cursors (
    queue text PRIMARY KEY CHECK (queue IN ('dispatch', 'status', 'schedule', 'trigger', 'file-intent', 'file-blob')),
    generation bigint NOT NULL DEFAULT 0,
    due_at timestamptz,
    organization_id uuid,
    workspace_id uuid,
    id uuid,
    pass_cutoff timestamptz,
    CHECK (num_nonnulls(due_at, organization_id, workspace_id, id, pass_cutoff) IN (0, 5)),
    CHECK (due_at <= pass_cutoff)
);

INSERT INTO due_scan_cursors (queue) VALUES ('dispatch'), ('status'), ('schedule'), ('trigger'), ('file-intent'), ('file-blob');

CREATE INDEX workspaces_deleted_cleanup ON workspaces (deleted_at, organization_id, id)
    WHERE status='deleted' AND cleanup_completed_at IS NULL;
CREATE INDEX workspaces_deleted_file_retirement ON workspaces (deleted_at, organization_id, id)
    WHERE status='deleted' AND files_retired_at IS NULL;
