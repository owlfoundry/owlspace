-- Apply this additive migration before rollout. Retire older Core replicas lacking OAuth
-- admission and revocation hooks before enabling issuance or advertising mcp_url.
-- Once grants exist, drain or revoke them before rolling back.

CREATE TABLE oauth_clients (
    client_id text PRIMARY KEY,
    registration_method text NOT NULL CHECK (registration_method IN ('cimd', 'dcr')),
    token_endpoint_auth_method text NOT NULL CHECK (token_endpoint_auth_method = 'none'),
    client_name text NOT NULL,
    redirect_uris text[] NOT NULL,
    grant_types text[] NOT NULL DEFAULT ARRAY['authorization_code', 'refresh_token'] CHECK (
        array_length(grant_types, 1) >= 1
        AND 'authorization_code' = ANY(grant_types)
        AND grant_types <@ ARRAY['authorization_code', 'refresh_token']
    ),
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX oauth_unconsented_dcr_age ON oauth_clients (created_at) WHERE registration_method = 'dcr';

CREATE TABLE oauth_grants (
    id uuid PRIMARY KEY,
    organization_id uuid NOT NULL,
    account_id uuid NOT NULL,
    client_id text NOT NULL REFERENCES oauth_clients (client_id),
    resource text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz NOT NULL,
    revoked_at timestamptz,
    UNIQUE (organization_id, id),
    FOREIGN KEY (organization_id, account_id) REFERENCES organization_members (organization_id, account_id)
);
CREATE INDEX oauth_live_account_grants ON oauth_grants (account_id, organization_id, id) WHERE revoked_at IS NULL;
CREATE INDEX oauth_grants_client ON oauth_grants (client_id);
CREATE INDEX oauth_grants_expiry ON oauth_grants (expires_at);

CREATE TABLE oauth_grant_workspaces (
    organization_id uuid NOT NULL,
    grant_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    scope text NOT NULL CHECK (scope IN ('read', 'write')),
    PRIMARY KEY (organization_id, grant_id, workspace_id),
    FOREIGN KEY (organization_id, grant_id) REFERENCES oauth_grants (organization_id, id) ON DELETE CASCADE,
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id) ON DELETE CASCADE
);
CREATE INDEX oauth_workspace_grants ON oauth_grant_workspaces (organization_id, workspace_id, grant_id);

CREATE TABLE oauth_auth_codes (
    id uuid PRIMARY KEY,
    organization_id uuid NOT NULL,
    grant_id uuid NOT NULL,
    verifier bytea NOT NULL CHECK (octet_length(verifier) = 32),
    redirect_uri text NOT NULL,
    code_challenge_s256 bytea NOT NULL CHECK (octet_length(code_challenge_s256) = 32),
    expires_at timestamptz NOT NULL,
    consumed_at timestamptz,
    FOREIGN KEY (organization_id, grant_id) REFERENCES oauth_grants (organization_id, id) ON DELETE CASCADE
);
CREATE INDEX oauth_auth_codes_expiry ON oauth_auth_codes (expires_at);
CREATE INDEX oauth_auth_codes_grant ON oauth_auth_codes (organization_id, grant_id);

CREATE TABLE oauth_tokens (
    id uuid PRIMARY KEY,
    organization_id uuid NOT NULL,
    grant_id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('access', 'refresh')),
    verifier bytea NOT NULL CHECK (octet_length(verifier) = 32),
    expires_at timestamptz NOT NULL,
    spent_at timestamptz,
    revoked_at timestamptz,
    FOREIGN KEY (organization_id, grant_id) REFERENCES oauth_grants (organization_id, id) ON DELETE CASCADE,
    CHECK (spent_at IS NULL OR kind = 'refresh')
);
CREATE INDEX oauth_tokens_grant ON oauth_tokens (organization_id, grant_id);
CREATE INDEX oauth_tokens_expiry ON oauth_tokens (expires_at);
CREATE UNIQUE INDEX oauth_unspent_refresh ON oauth_tokens (organization_id, grant_id)
    WHERE kind = 'refresh' AND spent_at IS NULL AND revoked_at IS NULL;
