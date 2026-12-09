-- Workspace replay log and durable native inbox.

CREATE TABLE workspace_event_heads (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    last_seq bigint NOT NULL DEFAULT 0 CHECK (last_seq >= 0),
    pruned_before_seq bigint NOT NULL DEFAULT 0 CHECK (pruned_before_seq >= 0 AND pruned_before_seq <= last_seq),
    PRIMARY KEY (organization_id, workspace_id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id) ON DELETE CASCADE
);

INSERT INTO workspace_event_heads (organization_id, workspace_id)
SELECT organization_id, id FROM workspaces
ON CONFLICT (organization_id, workspace_id) DO NOTHING;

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
    expires_at timestamptz,
    PRIMARY KEY (organization_id, workspace_id, seq),
    UNIQUE (event_id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id) ON DELETE CASCADE,
    CHECK (expires_at IS NULL OR expires_at > occurred_at)
);
CREATE INDEX workspace_events_expiry_idx ON workspace_events (organization_id, workspace_id, seq) WHERE expires_at IS NOT NULL;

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
    resolved_at timestamptz,
    title text CHECK (title IS NULL OR char_length(title) <= 200),
    body text CHECK (body IS NULL OR char_length(body) <= 4000),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    read_at timestamptz,
    archived_at timestamptz,
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id) ON DELETE CASCADE,
    FOREIGN KEY (recipient_account_id) REFERENCES accounts (id) ON DELETE CASCADE,
    CHECK (gate_id IS NULL OR category = 'needs_action'),
    CHECK (resolved_at IS NULL OR gate_id IS NOT NULL)
);
CREATE INDEX notifications_recipient_anchor_idx
    ON notifications (organization_id, workspace_id, recipient_account_id, anchor_kind, anchor_id, created_at DESC, id DESC);
CREATE INDEX notifications_active_idx ON notifications (organization_id, workspace_id, recipient_account_id, archived_at, read_at);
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
    push_update boolean NOT NULL DEFAULT false
);
