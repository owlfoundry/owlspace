-- OwlSpace Core v1: kanban and discussion (PostgreSQL 17).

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
CREATE INDEX workspace_events_expiry_idx ON workspace_events (organization_id, workspace_id, seq);

CREATE TABLE boards (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    project_id uuid,
    name text NOT NULL CHECK (char_length(btrim(name)) BETWEEN 1 AND 128),
    instructions text NOT NULL DEFAULT '' CHECK (char_length(instructions) <= 16000),
    assigned_agent_attention text NOT NULL DEFAULT 'only_mention' CHECK (assigned_agent_attention IN ('only_mention', 'all')),
    loop_guard_warning_override integer CHECK (loop_guard_warning_override >= 0),
    loop_guard_hard_stop_override integer CHECK (loop_guard_hard_stop_override >= 0),
    revision bigint NOT NULL DEFAULT 1 CHECK (revision > 0),
    archived_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    auto_archive_completed_days_override integer CHECK (auto_archive_completed_days_override >= 0),
    PRIMARY KEY (organization_id, workspace_id, id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces,
    FOREIGN KEY (organization_id, workspace_id, project_id) REFERENCES workspace_projects
);

CREATE TABLE columns (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    board_id uuid NOT NULL,
    id uuid NOT NULL,
    name text NOT NULL CHECK (char_length(btrim(name)) BETWEEN 1 AND 128),
    instructions text NOT NULL DEFAULT '' CHECK (char_length(instructions) <= 16000),
    category text NOT NULL CHECK (category IN ('backlog', 'ready', 'active', 'review', 'blocked', 'done', 'cancelled')),
    position bigint NOT NULL,
    is_default_for_category boolean NOT NULL DEFAULT false,
    revision bigint NOT NULL DEFAULT 1 CHECK (revision > 0),
    archived_at timestamptz,
    PRIMARY KEY (organization_id, workspace_id, board_id, id),
    FOREIGN KEY (organization_id, workspace_id, board_id) REFERENCES boards,
    CHECK (archived_at IS NULL OR NOT is_default_for_category)
);
CREATE UNIQUE INDEX columns_default_category_idx
    ON columns (organization_id, workspace_id, board_id, category) WHERE is_default_for_category;

CREATE TABLE milestones (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    name text NOT NULL CHECK (char_length(btrim(name)) BETWEEN 1 AND 128),
    description text NOT NULL DEFAULT '' CHECK (char_length(description) <= 16000),
    status text NOT NULL DEFAULT 'planned' CHECK (status IN ('planned', 'active', 'completed', 'cancelled')),
    target_date date,
    completed_at timestamptz,
    archived_at timestamptz,
    revision bigint NOT NULL DEFAULT 1 CHECK (revision > 0),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (organization_id, workspace_id, id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces,
    CHECK ((status = 'completed') = (completed_at IS NOT NULL))
);

CREATE TABLE labels (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    name text NOT NULL CHECK (char_length(btrim(name)) BETWEEN 1 AND 64),
    color text NOT NULL CHECK (color ~ '^#[0-9a-fA-F]{6}$'),
    description text NOT NULL DEFAULT '' CHECK (char_length(description) <= 500),
    revision bigint NOT NULL DEFAULT 1 CHECK (revision > 0),
    archived_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (organization_id, workspace_id, id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces
);
CREATE UNIQUE INDEX labels_workspace_name_idx ON labels (organization_id, workspace_id, lower(btrim(name)));

CREATE TABLE cards (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    board_id uuid NOT NULL,
    column_id uuid NOT NULL,
    project_id uuid,
    card_number bigint NOT NULL CHECK (card_number > 0),
    title text NOT NULL CHECK (btrim(title) <> ''),
    description text NOT NULL DEFAULT '',
    position bigint NOT NULL,
    revision bigint NOT NULL DEFAULT 1 CHECK (revision > 0),
    eligibility_generation bigint NOT NULL DEFAULT 1 CHECK (eligibility_generation > 0),
    execution_agent_id uuid,
    execution_authorizer_account_id uuid REFERENCES accounts,
    execution_authorizer_principal_id uuid,
    archived_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    priority text NOT NULL DEFAULT 'none' CHECK (priority IN ('none', 'low', 'medium', 'high', 'urgent')),
    parent_card_id uuid CONSTRAINT cards_check1 CHECK (parent_card_id <> id),
    milestone_id uuid,
    completed_at timestamptz,
    PRIMARY KEY (organization_id, workspace_id, id),
    UNIQUE (workspace_id, card_number),
    FOREIGN KEY (organization_id, workspace_id, board_id, column_id) REFERENCES columns,
    FOREIGN KEY (organization_id, workspace_id, project_id) REFERENCES workspace_projects,
    FOREIGN KEY (organization_id, workspace_id, execution_agent_id) REFERENCES agents,
    FOREIGN KEY (organization_id, workspace_id, execution_authorizer_principal_id) REFERENCES principals,
    CONSTRAINT cards_check CHECK (num_nonnulls(execution_authorizer_account_id, execution_authorizer_principal_id) = (execution_agent_id IS NOT NULL)::integer),
    FOREIGN KEY (organization_id, workspace_id, parent_card_id) REFERENCES cards,
    FOREIGN KEY (organization_id, workspace_id, milestone_id) REFERENCES milestones
);
CREATE INDEX cards_column_idx ON cards (organization_id, workspace_id, board_id, column_id, position, id);
CREATE INDEX cards_parent_idx ON cards (organization_id, workspace_id, parent_card_id) WHERE parent_card_id IS NOT NULL;
CREATE INDEX cards_milestone_idx ON cards (organization_id, workspace_id, milestone_id) WHERE milestone_id IS NOT NULL;
CREATE INDEX cards_auto_archive_idx ON cards (completed_at, organization_id, workspace_id, id)
    WHERE archived_at IS NULL AND completed_at IS NOT NULL;

CREATE TABLE card_assignees (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    card_id uuid NOT NULL,
    principal_id uuid NOT NULL,
    PRIMARY KEY (organization_id, workspace_id, card_id, principal_id),
    FOREIGN KEY (organization_id, workspace_id, card_id) REFERENCES cards,
    FOREIGN KEY (organization_id, workspace_id, principal_id) REFERENCES principals
);
CREATE INDEX card_assignees_reverse_idx ON card_assignees (organization_id, workspace_id, principal_id, card_id);

CREATE TABLE card_subscriptions (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    card_id uuid NOT NULL,
    account_id uuid NOT NULL REFERENCES accounts,
    state text NOT NULL CHECK (state IN ('following', 'unfollowed')),
    PRIMARY KEY (organization_id, workspace_id, card_id, account_id),
    FOREIGN KEY (organization_id, workspace_id, card_id) REFERENCES cards
);

CREATE TABLE card_dependencies (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    card_id uuid NOT NULL,
    prerequisite_id uuid NOT NULL,
    PRIMARY KEY (organization_id, workspace_id, card_id, prerequisite_id),
    FOREIGN KEY (organization_id, workspace_id, card_id) REFERENCES cards,
    FOREIGN KEY (organization_id, workspace_id, prerequisite_id) REFERENCES cards,
    CHECK (card_id <> prerequisite_id)
);
CREATE INDEX card_dependencies_reverse_idx ON card_dependencies (organization_id, workspace_id, prerequisite_id, card_id);

CREATE TABLE card_labels (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    card_id uuid NOT NULL,
    label_id uuid NOT NULL,
    PRIMARY KEY (organization_id, workspace_id, card_id, label_id),
    FOREIGN KEY (organization_id, workspace_id, card_id) REFERENCES cards,
    FOREIGN KEY (organization_id, workspace_id, label_id) REFERENCES labels
);
CREATE INDEX card_labels_reverse_idx ON card_labels (organization_id, workspace_id, label_id, card_id);

CREATE TABLE card_comments (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    card_id uuid NOT NULL,
    id uuid NOT NULL,
    author_account_id uuid REFERENCES accounts,
    author_principal_id uuid,
    body text NOT NULL,
    mentioned_account_ids uuid[] NOT NULL DEFAULT '{}',
    mentioned_agent_ids uuid[] NOT NULL DEFAULT '{}',
    edited_by_account_id uuid REFERENCES accounts,
    edited_by_principal_id uuid,
    revision bigint NOT NULL DEFAULT 1 CHECK (revision > 0),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    edited_at timestamptz,
    deleted_at timestamptz,
    PRIMARY KEY (organization_id, workspace_id, id),
    UNIQUE (organization_id, workspace_id, card_id, id),
    FOREIGN KEY (organization_id, workspace_id, card_id) REFERENCES cards,
    FOREIGN KEY (organization_id, workspace_id, author_principal_id) REFERENCES principals,
    FOREIGN KEY (organization_id, workspace_id, edited_by_principal_id) REFERENCES principals,
    CHECK (num_nonnulls(author_account_id, author_principal_id) = 1),
    CHECK (num_nonnulls(edited_by_account_id, edited_by_principal_id) = (edited_at IS NOT NULL)::integer)
);

CREATE TABLE card_comment_card_links (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    card_id uuid NOT NULL,
    comment_id uuid NOT NULL,
    target_card_id uuid NOT NULL,
    source text NOT NULL CHECK (source IN ('explicit', 'body_ref')),
    PRIMARY KEY (organization_id, workspace_id, card_id, comment_id, target_card_id, source),
    FOREIGN KEY (organization_id, workspace_id, card_id, comment_id) REFERENCES card_comments (organization_id, workspace_id, card_id, id),
    FOREIGN KEY (organization_id, workspace_id, target_card_id) REFERENCES cards
);
CREATE INDEX card_comment_card_links_reverse_idx ON card_comment_card_links (organization_id, workspace_id, target_card_id);

-- Core only inserts activity; replay and scheduler references are historical identifiers.
CREATE TABLE card_activity (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    card_id uuid NOT NULL,
    id uuid NOT NULL,
    actor_account_id uuid REFERENCES accounts,
    actor_principal_id uuid,
    principal_kind text NOT NULL,
    card_revision bigint NOT NULL CHECK (card_revision > 0),
    operation text NOT NULL,
    summary jsonb NOT NULL CHECK (jsonb_typeof(summary) = 'object'),
    schedule_run_id uuid,
    event_id uuid,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (organization_id, workspace_id, card_id, id),
    FOREIGN KEY (organization_id, workspace_id, card_id) REFERENCES cards,
    FOREIGN KEY (organization_id, workspace_id, actor_principal_id) REFERENCES principals,
    CONSTRAINT card_activity_principal_kind_check CHECK (principal_kind IN ('member', 'agent', 'system')),
    CONSTRAINT card_activity_actor_check CHECK (
        (principal_kind = 'member' AND num_nonnulls(actor_account_id, actor_principal_id) = 1)
        OR (principal_kind = 'agent' AND actor_account_id IS NULL AND actor_principal_id IS NOT NULL)
        OR (principal_kind = 'system' AND actor_account_id IS NULL AND actor_principal_id IS NULL
            AND operation IN ('archived', 'gate_opened'))
    )
);
CREATE INDEX card_activity_timeline_idx ON card_activity (organization_id, workspace_id, card_id, created_at DESC, id DESC);

CREATE TABLE work_claims (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    card_id uuid NOT NULL,
    id uuid NOT NULL,
    agent_id uuid NOT NULL,
    authorizer_account_id uuid REFERENCES accounts,
    authorizer_principal_id uuid,
    run_fence uuid NOT NULL UNIQUE,
    claimed_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    closed_at timestamptz,
    close_reason text,
    PRIMARY KEY (organization_id, workspace_id, card_id, id),
    FOREIGN KEY (organization_id, workspace_id, card_id) REFERENCES cards,
    FOREIGN KEY (organization_id, workspace_id, agent_id) REFERENCES agents,
    FOREIGN KEY (organization_id, workspace_id, authorizer_principal_id) REFERENCES principals,
    CHECK (num_nonnulls(authorizer_account_id, authorizer_principal_id) = 1),
    CHECK ((closed_at IS NULL) = (close_reason IS NULL))
);
CREATE UNIQUE INDEX work_claims_live_idx ON work_claims (organization_id, workspace_id, card_id) WHERE closed_at IS NULL;

CREATE TABLE blocking_gates (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    card_id uuid NOT NULL,
    id uuid NOT NULL,
    opener_account_id uuid REFERENCES accounts,
    opener_principal_id uuid,
    resolver_account_id uuid REFERENCES accounts,
    resolver_principal_id uuid,
    reason text NOT NULL CHECK (btrim(reason) <> ''),
    resolution_note text,
    opened_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    resolved_at timestamptz,
    system_opened boolean NOT NULL DEFAULT false,
    PRIMARY KEY (organization_id, workspace_id, id),
    FOREIGN KEY (organization_id, workspace_id, card_id) REFERENCES cards,
    FOREIGN KEY (organization_id, workspace_id, opener_principal_id) REFERENCES principals,
    FOREIGN KEY (organization_id, workspace_id, resolver_principal_id) REFERENCES principals,
    CONSTRAINT blocking_gates_check1 CHECK (num_nonnulls(resolver_account_id, resolver_principal_id) = (resolved_at IS NOT NULL)::integer),
    CONSTRAINT blocking_gates_check2 CHECK (resolution_note IS NULL OR resolved_at IS NOT NULL),
    CONSTRAINT blocking_gates_opener_check CHECK (
        num_nonnulls(opener_account_id, opener_principal_id) = (NOT system_opened)::integer
    )
);
CREATE UNIQUE INDEX blocking_gates_open_idx ON blocking_gates (organization_id, workspace_id, card_id) WHERE resolved_at IS NULL;

CREATE TABLE saved_views (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    name text NOT NULL CHECK (char_length(btrim(name)) BETWEEN 1 AND 128),
    board_id uuid,
    owner_account_id uuid REFERENCES accounts (id),
    created_by_account_id uuid REFERENCES accounts (id),
    created_by_agent_id uuid,
    definition jsonb NOT NULL CHECK ((jsonb_typeof(definition) = 'object'
        AND jsonb_typeof(definition->'filters') = 'object'
        AND jsonb_typeof(definition->'display') = 'object') IS TRUE),
    revision bigint NOT NULL DEFAULT 1 CHECK (revision > 0),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (organization_id, workspace_id, id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces,
    FOREIGN KEY (organization_id, workspace_id, board_id) REFERENCES boards,
    FOREIGN KEY (organization_id, workspace_id, created_by_agent_id) REFERENCES agents,
    CHECK (num_nonnulls(created_by_account_id, created_by_agent_id) = 1),
    CHECK (owner_account_id IS NULL OR (created_by_account_id IS NOT NULL AND owner_account_id = created_by_account_id))
);
CREATE INDEX saved_views_scope_idx ON saved_views (organization_id, workspace_id, board_id, owner_account_id, id);

CREATE TABLE saved_view_defaults (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    board_id uuid,
    account_id uuid REFERENCES accounts (id),
    view_id uuid NOT NULL,
    PRIMARY KEY (organization_id, workspace_id, id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces,
    FOREIGN KEY (organization_id, workspace_id, board_id) REFERENCES boards,
    FOREIGN KEY (organization_id, workspace_id, view_id) REFERENCES saved_views ON DELETE CASCADE,
    UNIQUE NULLS NOT DISTINCT (organization_id, workspace_id, board_id, account_id)
);
CREATE INDEX saved_view_defaults_view_idx ON saved_view_defaults (organization_id, workspace_id, view_id);

CREATE TABLE channels (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('public', 'private', 'dm', 'human_dm')),
    name text CHECK (name <> ''),
    topic text NOT NULL DEFAULT '',
    instructions text NOT NULL DEFAULT '',
    project_id uuid,
    is_default boolean NOT NULL DEFAULT false,
    posting_policy text,
    thread_epoch bigint NOT NULL DEFAULT 1 CHECK (thread_epoch > 0),
    loop_guard_warning_override integer CHECK (loop_guard_warning_override >= 0),
    loop_guard_hard_stop_override integer CHECK (loop_guard_hard_stop_override >= 0),
    dm_user_account_id uuid REFERENCES accounts,
    dm_agent_id uuid,
    revision bigint NOT NULL DEFAULT 1 CHECK (revision > 0),
    archived_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    human_low_account_id uuid,
    human_high_account_id uuid,
    PRIMARY KEY (organization_id, workspace_id, id),
    UNIQUE (workspace_id, dm_user_account_id, dm_agent_id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces,
    FOREIGN KEY (organization_id, workspace_id, project_id) REFERENCES workspace_projects,
    FOREIGN KEY (organization_id, workspace_id, dm_agent_id) REFERENCES agents ON DELETE NO ACTION,
    CHECK (NOT is_default OR (kind = 'public' AND name IS NOT DISTINCT FROM 'general' AND archived_at IS NULL)),
    FOREIGN KEY (organization_id, human_low_account_id)
        REFERENCES organization_members (organization_id, account_id),
    FOREIGN KEY (organization_id, human_high_account_id)
        REFERENCES organization_members (organization_id, account_id),
    CONSTRAINT channels_posting_policy_check CHECK (posting_policy IN ('all_members', 'writers_only', 'managers_only')),
    CONSTRAINT channels_shape_check CHECK (
        (kind IN ('public', 'private') AND dm_user_account_id IS NULL AND dm_agent_id IS NULL
            AND human_low_account_id IS NULL AND human_high_account_id IS NULL
            AND name IS NOT NULL AND posting_policy IS NOT NULL)
        OR (kind = 'dm' AND dm_user_account_id IS NOT NULL AND dm_agent_id IS NOT NULL
            AND human_low_account_id IS NULL AND human_high_account_id IS NULL
            AND posting_policy IS NULL AND loop_guard_warning_override IS NULL AND loop_guard_hard_stop_override IS NULL
            AND NOT is_default)
        OR (kind = 'human_dm' AND human_low_account_id IS NOT NULL AND human_high_account_id IS NOT NULL
            AND human_low_account_id < human_high_account_id
            AND dm_user_account_id IS NULL AND dm_agent_id IS NULL AND project_id IS NULL
            AND posting_policy IS NULL AND loop_guard_warning_override IS NULL AND loop_guard_hard_stop_override IS NULL
            AND name IS NULL AND NOT is_default AND thread_epoch = 1)
    )
);
CREATE UNIQUE INDEX channels_default_idx ON channels (organization_id, workspace_id) WHERE is_default;
CREATE UNIQUE INDEX channels_human_dm_pair_idx ON channels
    (organization_id, workspace_id, human_low_account_id, human_high_account_id) WHERE kind = 'human_dm';

CREATE TABLE channel_members (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    channel_id uuid NOT NULL,
    account_id uuid,
    agent_id uuid,
    role text NOT NULL CHECK (role IN ('manager', 'member')),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY (organization_id, workspace_id, channel_id) REFERENCES channels,
    FOREIGN KEY (organization_id, account_id) REFERENCES organization_members,
    FOREIGN KEY (organization_id, workspace_id, agent_id) REFERENCES agents,
    CHECK (num_nonnulls(account_id, agent_id) = 1)
);
CREATE UNIQUE INDEX channel_members_account_idx ON channel_members (organization_id, workspace_id, channel_id, account_id)
    WHERE account_id IS NOT NULL;
CREATE UNIQUE INDEX channel_members_agent_idx ON channel_members (organization_id, workspace_id, channel_id, agent_id)
    WHERE agent_id IS NOT NULL;

CREATE TABLE channel_messages (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    channel_id uuid NOT NULL,
    id uuid NOT NULL,
    seq bigint NOT NULL CHECK (seq > 0),
    entry_kind text NOT NULL CHECK (entry_kind IN ('message', 'context_divider')),
    thread_epoch bigint NOT NULL CHECK (thread_epoch > 0),
    author_account_id uuid REFERENCES accounts,
    author_principal_id uuid,
    body text NOT NULL,
    mentioned_account_ids uuid[] NOT NULL DEFAULT '{}',
    mentioned_agent_ids uuid[] NOT NULL DEFAULT '{}',
    edited_by_account_id uuid REFERENCES accounts,
    edited_by_principal_id uuid,
    revision bigint NOT NULL DEFAULT 1 CHECK (revision > 0),
    deleted_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    edited_at timestamptz,
    PRIMARY KEY (organization_id, workspace_id, id),
    UNIQUE (organization_id, workspace_id, channel_id, id),
    UNIQUE (organization_id, workspace_id, channel_id, seq),
    FOREIGN KEY (organization_id, workspace_id, channel_id) REFERENCES channels,
    FOREIGN KEY (organization_id, workspace_id, author_principal_id) REFERENCES principals,
    FOREIGN KEY (organization_id, workspace_id, edited_by_principal_id) REFERENCES principals,
    CHECK (num_nonnulls(author_account_id, author_principal_id) = 1),
    CHECK (num_nonnulls(edited_by_account_id, edited_by_principal_id) = (edited_at IS NOT NULL)::integer)
);

CREATE TABLE channel_read_cursors (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    channel_id uuid NOT NULL,
    account_id uuid REFERENCES accounts,
    agent_id uuid,
    thread_epoch bigint,
    position_seq bigint NOT NULL DEFAULT 0 CHECK (position_seq >= 0),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY (organization_id, workspace_id, channel_id) REFERENCES channels,
    FOREIGN KEY (organization_id, workspace_id, agent_id) REFERENCES agents,
    CHECK ((account_id IS NOT NULL AND agent_id IS NULL AND thread_epoch IS NULL)
        OR (account_id IS NULL AND agent_id IS NOT NULL AND thread_epoch IS NOT NULL AND thread_epoch > 0))
);
CREATE UNIQUE INDEX channel_read_cursors_account_idx ON channel_read_cursors (organization_id, workspace_id, channel_id, account_id)
    WHERE account_id IS NOT NULL;
CREATE UNIQUE INDEX channel_read_cursors_agent_idx ON channel_read_cursors (organization_id, workspace_id, channel_id, agent_id, thread_epoch)
    WHERE agent_id IS NOT NULL;

CREATE TABLE channel_message_card_links (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    channel_id uuid NOT NULL,
    message_id uuid NOT NULL,
    card_id uuid NOT NULL,
    source text NOT NULL CHECK (source IN ('explicit', 'body_ref', 'created_from_message')),
    PRIMARY KEY (organization_id, workspace_id, channel_id, message_id, card_id, source),
    FOREIGN KEY (organization_id, workspace_id, channel_id, message_id) REFERENCES channel_messages (organization_id, workspace_id, channel_id, id),
    FOREIGN KEY (organization_id, workspace_id, card_id) REFERENCES cards
);
CREATE INDEX channel_message_card_links_card_idx ON channel_message_card_links (organization_id, workspace_id, card_id, channel_id, message_id);

-- Complete foreign-key cycles after creating both tables.
ALTER TABLE cards ADD CONSTRAINT cards_execution_assignee_fk
    FOREIGN KEY (organization_id, workspace_id, id, execution_agent_id) REFERENCES card_assignees;
