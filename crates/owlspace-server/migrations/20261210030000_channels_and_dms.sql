ALTER TABLE workspaces
    ADD COLUMN public_channel_creation_policy text NOT NULL DEFAULT 'members_and_admins'
        CHECK (public_channel_creation_policy IN ('members_and_admins', 'admins_only')),
    ADD COLUMN private_channel_creation_policy text NOT NULL DEFAULT 'members_and_admins'
        CHECK (private_channel_creation_policy IN ('members_and_admins', 'admins_only'));

CREATE TABLE channels (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('public', 'private', 'dm')),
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
    PRIMARY KEY (organization_id, workspace_id, id),
    UNIQUE (workspace_id, dm_user_account_id, dm_agent_id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces,
    FOREIGN KEY (organization_id, workspace_id, project_id) REFERENCES workspace_projects,
    FOREIGN KEY (organization_id, workspace_id, dm_agent_id) REFERENCES agents ON DELETE NO ACTION,
    CHECK (NOT is_default OR (kind = 'public' AND name IS NOT DISTINCT FROM 'general' AND archived_at IS NULL)),
    CHECK ((kind = 'dm' AND dm_user_account_id IS NOT NULL AND dm_agent_id IS NOT NULL
            AND posting_policy IS NULL AND loop_guard_warning_override IS NULL AND loop_guard_hard_stop_override IS NULL
            AND NOT is_default)
        OR (kind IN ('public', 'private') AND dm_user_account_id IS NULL AND dm_agent_id IS NULL
            AND name IS NOT NULL AND posting_policy IS NOT NULL AND posting_policy IN ('all_members', 'managers_only')))
);
CREATE UNIQUE INDEX channels_default_idx ON channels (organization_id, workspace_id) WHERE is_default;

INSERT INTO channels (organization_id, workspace_id, id, kind, name, is_default, posting_policy)
SELECT organization_id, id, gen_random_uuid(), 'public', 'general', true, 'all_members' FROM workspaces
ON CONFLICT DO NOTHING;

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

ALTER TABLE attachments ADD COLUMN message_id uuid;
ALTER TABLE attachments ADD CONSTRAINT attachments_message_fk
    FOREIGN KEY (organization_id, workspace_id, message_id) REFERENCES channel_messages;
ALTER TABLE attachments ALTER COLUMN comment_id DROP NOT NULL;
ALTER TABLE attachments ADD CONSTRAINT attachments_owner_xor CHECK (num_nonnulls(comment_id, message_id) = 1);
CREATE INDEX attachments_message_idx ON attachments (organization_id, workspace_id, message_id) WHERE message_id IS NOT NULL;
