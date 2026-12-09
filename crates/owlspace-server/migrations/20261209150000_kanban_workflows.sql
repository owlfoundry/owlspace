-- Kanban uses Workspace-scoped identities; a Card's category comes from its Column.
ALTER TABLE workspaces ADD COLUMN last_card_number bigint NOT NULL DEFAULT 0 CHECK (last_card_number >= 0);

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
    PRIMARY KEY (organization_id, workspace_id, id),
    UNIQUE (workspace_id, card_number),
    FOREIGN KEY (organization_id, workspace_id, board_id, column_id) REFERENCES columns,
    FOREIGN KEY (organization_id, workspace_id, project_id) REFERENCES workspace_projects,
    FOREIGN KEY (organization_id, workspace_id, execution_agent_id) REFERENCES agents,
    FOREIGN KEY (organization_id, workspace_id, execution_authorizer_principal_id) REFERENCES principals,
    CHECK (num_nonnulls(execution_authorizer_account_id, execution_authorizer_principal_id) = (execution_agent_id IS NOT NULL)::integer)
);
CREATE INDEX cards_column_idx ON cards (organization_id, workspace_id, board_id, column_id, position, id);

CREATE TABLE card_assignees (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    card_id uuid NOT NULL,
    principal_id uuid NOT NULL,
    PRIMARY KEY (organization_id, workspace_id, card_id, principal_id),
    FOREIGN KEY (organization_id, workspace_id, card_id) REFERENCES cards,
    FOREIGN KEY (organization_id, workspace_id, principal_id) REFERENCES principals
);
ALTER TABLE cards ADD CONSTRAINT cards_execution_assignee_fk
    FOREIGN KEY (organization_id, workspace_id, id, execution_agent_id) REFERENCES card_assignees;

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
    principal_kind text NOT NULL CHECK (principal_kind IN ('member', 'agent')),
    card_revision bigint NOT NULL CHECK (card_revision > 0),
    operation text NOT NULL,
    summary jsonb NOT NULL CHECK (jsonb_typeof(summary) = 'object'),
    schedule_run_id uuid,
    event_id uuid,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (organization_id, workspace_id, card_id, id),
    FOREIGN KEY (organization_id, workspace_id, card_id) REFERENCES cards,
    FOREIGN KEY (organization_id, workspace_id, actor_principal_id) REFERENCES principals,
    CHECK (num_nonnulls(actor_account_id, actor_principal_id) = 1 AND (principal_kind <> 'agent' OR actor_principal_id IS NOT NULL))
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
    PRIMARY KEY (organization_id, workspace_id, id),
    FOREIGN KEY (organization_id, workspace_id, card_id) REFERENCES cards,
    FOREIGN KEY (organization_id, workspace_id, opener_principal_id) REFERENCES principals,
    FOREIGN KEY (organization_id, workspace_id, resolver_principal_id) REFERENCES principals,
    CHECK (num_nonnulls(opener_account_id, opener_principal_id) = 1),
    CHECK (num_nonnulls(resolver_account_id, resolver_principal_id) = (resolved_at IS NOT NULL)::integer),
    CHECK (resolution_note IS NULL OR resolved_at IS NOT NULL)
);
CREATE UNIQUE INDEX blocking_gates_open_idx ON blocking_gates (organization_id, workspace_id, card_id) WHERE resolved_at IS NULL;
ALTER TABLE notifications ADD CONSTRAINT notifications_gate_fk
    FOREIGN KEY (organization_id, workspace_id, gate_id) REFERENCES blocking_gates;

CREATE TABLE attachments (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    comment_id uuid NOT NULL,
    storage_key text NOT NULL UNIQUE,
    size_bytes bigint NOT NULL CHECK (size_bytes >= 0),
    sha256 text NOT NULL CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    content_type text NOT NULL,
    filename text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    deleted_at timestamptz,
    PRIMARY KEY (organization_id, workspace_id, id),
    FOREIGN KEY (organization_id, workspace_id, comment_id) REFERENCES card_comments
);
CREATE INDEX attachments_comment_idx ON attachments (organization_id, workspace_id, comment_id);

-- Workspace actor_principal_id already supports member and Agent principals. Preserve
-- that uniqueness and time new inserts with wall-clock time, not transaction start.
ALTER TABLE idempotency_records ADD COLUMN created_at timestamptz;
ALTER TABLE idempotency_records ALTER COLUMN created_at SET DEFAULT clock_timestamp();
CREATE INDEX idempotency_records_principal_window_idx
    ON idempotency_records (organization_id, workspace_id, actor_principal_id, operation, created_at DESC)
    WHERE actor_principal_id IS NOT NULL AND created_at IS NOT NULL;
