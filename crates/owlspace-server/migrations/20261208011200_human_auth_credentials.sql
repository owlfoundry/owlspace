CREATE TABLE local_credentials (
    account_id uuid PRIMARY KEY REFERENCES accounts (id),
    email text NOT NULL UNIQUE CHECK (email = lower(btrim(email)) AND email <> ''),
    password_hash text NOT NULL CHECK (password_hash LIKE '$argon2id$%'),
    password_version bigint NOT NULL DEFAULT 1 CHECK (password_version > 0),
    must_change_password boolean NOT NULL DEFAULT false
);

CREATE TABLE password_reset_tokens (
    id uuid PRIMARY KEY,
    account_id uuid NOT NULL REFERENCES local_credentials (account_id),
    verifier bytea NOT NULL CHECK (octet_length(verifier) = 32),
    password_version bigint NOT NULL CHECK (password_version > 0),
    expires_at timestamptz NOT NULL,
    consumed_at timestamptz
);
CREATE INDEX password_reset_tokens_expiry ON password_reset_tokens (expires_at);

CREATE TABLE projection_revisions (
    project_id text NOT NULL,
    app_id text NOT NULL,
    subject uuid NOT NULL,
    revision bigint NOT NULL CHECK (revision > 0),
    disabled boolean NOT NULL,
    disabled_revision bigint NOT NULL DEFAULT 0 CHECK (disabled_revision BETWEEN 0 AND revision),
    PRIMARY KEY (project_id, app_id, subject)
);

CREATE TABLE identity_bindings (
    project_id text NOT NULL,
    subject uuid NOT NULL,
    account_id uuid NOT NULL REFERENCES accounts (id),
    PRIMARY KEY (project_id, subject),
    UNIQUE (project_id, account_id),
    UNIQUE (project_id, subject, account_id)
);

CREATE TABLE bff_sessions (
    id uuid PRIMARY KEY,
    account_id uuid NOT NULL REFERENCES accounts (id),
    verifier bytea NOT NULL CHECK (octet_length(verifier) = 32),
    password_version bigint CHECK (password_version > 0),
    password_confirmed_at timestamptz,
    owlauth_project_id text,
    owlauth_subject uuid,
    owlauth_app_id text,
    provider_session_id uuid,
    provider_tokens bytea,
    provider_access_expires_at timestamptz,
    refresh_claim uuid,
    refresh_deadline timestamptz,
    expires_at timestamptz NOT NULL,
    revoked_at timestamptz,
    CHECK ((refresh_claim IS NULL) = (refresh_deadline IS NULL)),
    FOREIGN KEY (owlauth_project_id, owlauth_subject, account_id)
        REFERENCES identity_bindings (project_id, subject, account_id),
    CHECK ((password_version IS NOT NULL AND owlauth_project_id IS NULL AND owlauth_subject IS NULL
            AND owlauth_app_id IS NULL AND provider_session_id IS NULL AND provider_tokens IS NULL
            AND provider_access_expires_at IS NULL AND refresh_claim IS NULL)
        OR (password_version IS NULL AND password_confirmed_at IS NULL AND owlauth_project_id IS NOT NULL
            AND owlauth_subject IS NOT NULL AND owlauth_app_id IS NOT NULL AND provider_session_id IS NOT NULL
            AND ((provider_tokens IS NOT NULL AND provider_access_expires_at IS NOT NULL)
                OR (revoked_at IS NOT NULL AND provider_tokens IS NULL AND provider_access_expires_at IS NULL AND refresh_claim IS NULL))))
);
CREATE INDEX bff_sessions_account ON bff_sessions (account_id) WHERE revoked_at IS NULL;
CREATE INDEX bff_sessions_expiry ON bff_sessions (expires_at);
CREATE INDEX bff_sessions_refresh_deadline ON bff_sessions (refresh_deadline) WHERE refresh_deadline IS NOT NULL;

CREATE TABLE personal_access_tokens (
    id uuid PRIMARY KEY,
    account_id uuid NOT NULL,
    organization_id uuid NOT NULL,
    verifier bytea NOT NULL CHECK (octet_length(verifier) = 32),
    label text NOT NULL CHECK (char_length(label) BETWEEN 1 AND 100),
    surface text NOT NULL CHECK (surface IN ('mcp_only', 'all')),
    expires_at timestamptz,
    revoked_at timestamptz,
    setup_id uuid UNIQUE,
    UNIQUE (organization_id, id),
    FOREIGN KEY (organization_id, account_id) REFERENCES organization_members (organization_id, account_id)
);
CREATE INDEX personal_access_tokens_account ON personal_access_tokens (account_id) WHERE revoked_at IS NULL;

CREATE TABLE personal_access_token_workspaces (
    organization_id uuid NOT NULL,
    token_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    scope text NOT NULL CHECK (scope IN ('read', 'write')),
    PRIMARY KEY (organization_id, token_id, workspace_id),
    FOREIGN KEY (organization_id, token_id) REFERENCES personal_access_tokens (organization_id, id) ON DELETE CASCADE,
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id)
);

CREATE TABLE pat_exchange_codes (
    id uuid PRIMARY KEY,
    account_id uuid NOT NULL,
    organization_id uuid NOT NULL,
    verifier bytea NOT NULL CHECK (octet_length(verifier) = 32),
    label text NOT NULL CHECK (char_length(label) BETWEEN 1 AND 100),
    surface text NOT NULL CHECK (surface IN ('mcp_only', 'all')),
    pat_expires_at timestamptz,
    expires_at timestamptz NOT NULL,
    consumed_at timestamptz,
    revoked_at timestamptz,
    UNIQUE (organization_id, id),
    FOREIGN KEY (organization_id, account_id) REFERENCES organization_members (organization_id, account_id)
);
CREATE INDEX pat_exchange_codes_account ON pat_exchange_codes (account_id) WHERE consumed_at IS NULL AND revoked_at IS NULL;
CREATE INDEX pat_exchange_codes_expiry ON pat_exchange_codes (expires_at);

CREATE TABLE pat_exchange_code_workspaces (
    organization_id uuid NOT NULL,
    code_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    scope text NOT NULL CHECK (scope IN ('read', 'write')),
    PRIMARY KEY (organization_id, code_id, workspace_id),
    FOREIGN KEY (organization_id, code_id) REFERENCES pat_exchange_codes (organization_id, id) ON DELETE CASCADE,
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id)
);

CREATE TABLE webhook_receipts (
    project_id text NOT NULL,
    app_id text NOT NULL,
    event_id uuid NOT NULL,
    received_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (project_id, app_id, event_id)
);

CREATE TABLE auth_rate_limits (
    bucket text NOT NULL,
    lookup bytea NOT NULL CHECK (octet_length(lookup) = 32),
    expires_at timestamptz NOT NULL,
    attempts integer NOT NULL CHECK (attempts > 0),
    PRIMARY KEY (bucket, lookup)
);
CREATE INDEX auth_rate_limits_expiry ON auth_rate_limits (expires_at);
