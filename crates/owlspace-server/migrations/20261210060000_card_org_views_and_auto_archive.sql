ALTER TABLE workspaces ADD COLUMN auto_archive_completed_days integer CHECK (auto_archive_completed_days > 0);
ALTER TABLE boards ADD COLUMN auto_archive_completed_days_override integer CHECK (auto_archive_completed_days_override >= 0);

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
CREATE INDEX card_assignees_reverse_idx ON card_assignees (organization_id, workspace_id, principal_id, card_id);

ALTER TABLE cards
    ADD COLUMN priority text NOT NULL DEFAULT 'none' CHECK (priority IN ('none', 'low', 'medium', 'high', 'urgent')),
    ADD COLUMN parent_card_id uuid CHECK (parent_card_id <> id),
    ADD COLUMN milestone_id uuid,
    ADD COLUMN completed_at timestamptz,
    ADD FOREIGN KEY (organization_id, workspace_id, parent_card_id) REFERENCES cards,
    ADD FOREIGN KEY (organization_id, workspace_id, milestone_id) REFERENCES milestones;
CREATE INDEX cards_parent_idx ON cards (organization_id, workspace_id, parent_card_id) WHERE parent_card_id IS NOT NULL;
CREATE INDEX cards_milestone_idx ON cards (organization_id, workspace_id, milestone_id) WHERE milestone_id IS NOT NULL;

UPDATE cards c SET completed_at = COALESCE((
    SELECT a.created_at FROM card_activity a
    WHERE (a.organization_id, a.workspace_id, a.card_id) = (c.organization_id, c.workspace_id, c.id)
      AND a.summary #>> '{location,from,category}' NOT IN ('done', 'cancelled')
      AND a.summary #>> '{location,to,category}' IN ('done', 'cancelled')
    ORDER BY a.card_revision DESC, a.created_at DESC, a.id DESC LIMIT 1
), c.updated_at)
FROM columns k
WHERE (k.organization_id, k.workspace_id, k.board_id, k.id) = (c.organization_id, c.workspace_id, c.board_id, c.column_id)
  AND k.category IN ('done', 'cancelled');

CREATE INDEX cards_auto_archive_idx ON cards (completed_at, organization_id, workspace_id, id)
    WHERE archived_at IS NULL AND completed_at IS NOT NULL;

ALTER TABLE card_activity
    DROP CONSTRAINT card_activity_principal_kind_check,
    DROP CONSTRAINT card_activity_check,
    ADD CONSTRAINT card_activity_principal_kind_check CHECK (principal_kind IN ('member', 'agent', 'system')),
    ADD CONSTRAINT card_activity_actor_check CHECK (
        (principal_kind = 'member' AND num_nonnulls(actor_account_id, actor_principal_id) = 1)
        OR (principal_kind = 'agent' AND actor_account_id IS NULL AND actor_principal_id IS NOT NULL)
        OR (principal_kind = 'system' AND actor_account_id IS NULL AND actor_principal_id IS NULL AND operation = 'archived')
    );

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
