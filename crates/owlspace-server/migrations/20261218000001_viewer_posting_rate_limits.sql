CREATE TABLE viewer_posting_rate_limits (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    account_id uuid NOT NULL REFERENCES accounts (id),
    minute_start timestamptz NOT NULL,
    minute_count bigint NOT NULL CHECK (minute_count > 0),
    hour_start timestamptz NOT NULL,
    hour_count bigint NOT NULL CHECK (hour_count > 0),
    updated_at timestamptz NOT NULL,
    PRIMARY KEY (organization_id, workspace_id, account_id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id)
);
CREATE INDEX viewer_posting_rate_limits_expiry ON viewer_posting_rate_limits (hour_start);

CREATE INDEX outbound_webhooks_namespace_idx ON outbound_webhooks (organization_id, workspace_id);
