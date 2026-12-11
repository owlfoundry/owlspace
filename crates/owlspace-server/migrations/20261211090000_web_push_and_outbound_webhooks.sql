ALTER TABLE workspaces ADD COLUMN inherit_org_webhooks boolean NOT NULL DEFAULT true;
ALTER TABLE bff_sessions ADD COLUMN push_enrollment_generation bigint NOT NULL DEFAULT 0 CHECK (push_enrollment_generation >= 0);
ALTER TABLE bff_sessions ADD CONSTRAINT bff_sessions_account_id_id_key UNIQUE (account_id, id);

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
