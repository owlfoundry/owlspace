-- OwlSpace Core: identity and authority (PostgreSQL 17).

CREATE TABLE accounts (
    id uuid PRIMARY KEY,
    email text CHECK (email IS NULL OR (email <> '' AND email = lower(btrim(email)))),
    display_name text NOT NULL CHECK (display_name <> ''),
    status text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'disabled')),
    disabled_by_owlauth boolean NOT NULL DEFAULT false CHECK (NOT disabled_by_owlauth OR status = 'disabled')
);
CREATE INDEX accounts_email_idx ON accounts (email) WHERE email IS NOT NULL;

CREATE TABLE organizations (
    id uuid PRIMARY KEY,
    kind text NOT NULL CHECK (kind IN ('fixed', 'team')),
    name text NOT NULL CHECK (name <> ''),
    default_workspace_id uuid NOT NULL,
    loop_guard_warning_override integer CHECK (loop_guard_warning_override >= 0),
    loop_guard_hard_stop_override integer CHECK (loop_guard_hard_stop_override >= 0)
);
CREATE UNIQUE INDEX organizations_fixed_idx ON organizations (kind) WHERE kind = 'fixed';

CREATE TABLE organization_members (
    organization_id uuid NOT NULL REFERENCES organizations (id),
    account_id uuid NOT NULL REFERENCES accounts (id),
    role text NOT NULL CHECK (role IN ('owner', 'admin', 'member', 'viewer')),
    active boolean NOT NULL DEFAULT true,
    PRIMARY KEY (organization_id, account_id)
);

CREATE INDEX organization_members_active_account ON organization_members (account_id, organization_id) WHERE active;

CREATE TABLE workspaces (
    organization_id uuid NOT NULL REFERENCES organizations (id),
    id uuid NOT NULL,
    name text NOT NULL CHECK (name <> ''),
    default_access text NOT NULL DEFAULT 'write' CHECK (default_access IN ('write', 'read', 'none')),
    status text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'archived', 'deleted')),
    deleted_at timestamptz,
    files_retired_at timestamptz,
    cleanup_step smallint NOT NULL DEFAULT 0,
    cleanup_completed_at timestamptz,
    default_project_id uuid,
    last_card_number bigint NOT NULL DEFAULT 0 CHECK (last_card_number >= 0),
    public_channel_creation_policy text NOT NULL DEFAULT 'members_and_admins'
        CHECK (public_channel_creation_policy IN ('members_and_admins', 'admins_only')),
    private_channel_creation_policy text NOT NULL DEFAULT 'members_and_admins'
        CHECK (private_channel_creation_policy IN ('members_and_admins', 'admins_only')),
    auto_archive_completed_days integer CHECK (auto_archive_completed_days BETWEEN 1 AND 3650),
    loop_guard_warning_override integer CHECK (loop_guard_warning_override >= 0),
    loop_guard_hard_stop_override integer CHECK (loop_guard_hard_stop_override >= 0),
    inherit_org_webhooks boolean NOT NULL DEFAULT true,
    PRIMARY KEY (organization_id, id),
    UNIQUE (id)
);

CREATE TABLE members (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    account_id uuid NOT NULL,
    role text NOT NULL CHECK (role IN ('admin', 'member', 'viewer')),
    active boolean NOT NULL DEFAULT true,
    PRIMARY KEY (organization_id, workspace_id, id),
    UNIQUE (organization_id, workspace_id, account_id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id),
    FOREIGN KEY (organization_id, account_id) REFERENCES organization_members (organization_id, account_id)
);
CREATE INDEX members_organization_account_idx ON members (organization_id, account_id, workspace_id);

CREATE TABLE principals (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    kind text NOT NULL,
    member_id uuid,
    agent_id uuid,
    PRIMARY KEY (organization_id, workspace_id, id),
    UNIQUE (organization_id, workspace_id, member_id),
    CONSTRAINT principals_agent_unique UNIQUE (organization_id, workspace_id, agent_id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id),
    FOREIGN KEY (organization_id, workspace_id, member_id) REFERENCES members (organization_id, workspace_id, id),
    CONSTRAINT principals_target CHECK (
        (kind = 'member' AND member_id IS NOT NULL AND agent_id IS NULL)
        OR (kind = 'agent' AND member_id IS NULL AND agent_id IS NOT NULL AND agent_id = id)
    )
);

CREATE TABLE invites (
    organization_id uuid NOT NULL REFERENCES organizations (id),
    workspace_id uuid,
    id uuid NOT NULL,
    verifier bytea NOT NULL UNIQUE CHECK (octet_length(verifier) = 32),
    role text NOT NULL CHECK (role IN ('admin', 'member', 'viewer')),
    max_uses integer CHECK (max_uses > 0),
    uses_count integer NOT NULL DEFAULT 0 CHECK (uses_count >= 0 AND (max_uses IS NULL OR uses_count <= max_uses)),
    expires_at timestamptz,
    revoked_at timestamptz,
    PRIMARY KEY (organization_id, id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id),
    CHECK (role = 'viewer' OR (max_uses IS NOT NULL AND expires_at IS NOT NULL))
);
CREATE INDEX invites_expiry ON invites (expires_at) WHERE expires_at IS NOT NULL;

CREATE TABLE groups (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    name text NOT NULL CHECK (name <> ''),
    PRIMARY KEY (organization_id, workspace_id, id),
    UNIQUE (organization_id, workspace_id, name),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id)
);

CREATE TABLE group_principals (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    group_id uuid NOT NULL,
    principal_id uuid NOT NULL,
    PRIMARY KEY (organization_id, workspace_id, group_id, principal_id),
    FOREIGN KEY (organization_id, workspace_id, group_id) REFERENCES groups (organization_id, workspace_id, id),
    FOREIGN KEY (organization_id, workspace_id, principal_id) REFERENCES principals (organization_id, workspace_id, id)
);
CREATE INDEX group_principals_principal_idx ON group_principals (organization_id, workspace_id, principal_id);

-- Timestamp new records with wall-clock time, not transaction start.
CREATE TABLE idempotency_records (
    organization_id uuid NOT NULL,
    workspace_id uuid,
    actor_account_id uuid,
    actor_principal_id uuid,
    operation text NOT NULL,
    key text NOT NULL CHECK (char_length(key) BETWEEN 1 AND 255),
    request_hash bytea NOT NULL CHECK (octet_length(request_hash) = 32),
    result_id uuid NOT NULL,
    expires_at timestamptz NOT NULL,
    created_at timestamptz DEFAULT clock_timestamp(),
    UNIQUE NULLS NOT DISTINCT (organization_id, workspace_id, actor_account_id, actor_principal_id, operation, key),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id),
    FOREIGN KEY (organization_id, actor_account_id) REFERENCES organization_members (organization_id, account_id),
    FOREIGN KEY (organization_id, workspace_id, actor_principal_id) REFERENCES principals (organization_id, workspace_id, id),
    CHECK ((workspace_id IS NULL AND actor_account_id IS NOT NULL AND actor_principal_id IS NULL)
        OR (workspace_id IS NOT NULL AND ((actor_account_id IS NOT NULL) <> (actor_principal_id IS NOT NULL))))
);
CREATE INDEX idempotency_records_expiry ON idempotency_records (expires_at);
CREATE INDEX idempotency_records_principal_window_idx
    ON idempotency_records (organization_id, workspace_id, actor_principal_id, operation, created_at DESC)
    WHERE actor_principal_id IS NOT NULL AND created_at IS NOT NULL;

-- Core only appends audit events. Targets are historical identifiers, not live grants.
CREATE TABLE audit_events (
    id uuid PRIMARY KEY,
    organization_id uuid NOT NULL,
    workspace_id uuid,
    actor_account_id uuid,
    actor_principal_id uuid,
    operation text NOT NULL,
    target_id uuid NOT NULL,
    details jsonb,
    occurred_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id),
    FOREIGN KEY (organization_id, actor_account_id) REFERENCES organization_members (organization_id, account_id),
    FOREIGN KEY (organization_id, workspace_id, actor_principal_id) REFERENCES principals (organization_id, workspace_id, id),
    CONSTRAINT audit_events_actor_check CHECK (
        (operation = 'schedule.circuit_pause' AND workspace_id IS NOT NULL
            AND num_nonnulls(actor_account_id, actor_principal_id) = 0)
        OR (operation <> 'schedule.circuit_pause' AND (
            (workspace_id IS NULL AND actor_account_id IS NOT NULL AND actor_principal_id IS NULL)
            OR (workspace_id IS NOT NULL AND num_nonnulls(actor_account_id, actor_principal_id) = 1)
        ))
    )
);
CREATE INDEX audit_events_retention_idx ON audit_events (organization_id, occurred_at, id);
CREATE INDEX audit_events_scope_idx ON audit_events (organization_id, workspace_id, occurred_at, id);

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
    push_enrollment_generation bigint NOT NULL DEFAULT 0 CHECK (push_enrollment_generation >= 0),
    CHECK ((refresh_claim IS NULL) = (refresh_deadline IS NULL)),
    FOREIGN KEY (owlauth_project_id, owlauth_subject, account_id)
        REFERENCES identity_bindings (project_id, subject, account_id),
    CHECK ((password_version IS NOT NULL AND owlauth_project_id IS NULL AND owlauth_subject IS NULL
            AND owlauth_app_id IS NULL AND provider_session_id IS NULL AND provider_tokens IS NULL
            AND provider_access_expires_at IS NULL AND refresh_claim IS NULL)
        OR (password_version IS NULL AND password_confirmed_at IS NULL AND owlauth_project_id IS NOT NULL
            AND owlauth_subject IS NOT NULL AND owlauth_app_id IS NOT NULL AND provider_session_id IS NOT NULL
            AND ((provider_tokens IS NOT NULL AND provider_access_expires_at IS NOT NULL)
                OR (revoked_at IS NOT NULL AND provider_tokens IS NULL AND provider_access_expires_at IS NULL AND refresh_claim IS NULL)))),
    CONSTRAINT bff_sessions_account_id_id_key UNIQUE (account_id, id)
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
CREATE INDEX personal_access_tokens_retention ON personal_access_tokens (LEAST(revoked_at, expires_at), id)
    WHERE LEAST(revoked_at, expires_at) IS NOT NULL;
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
CREATE INDEX webhook_receipts_received_at ON webhook_receipts (received_at);

CREATE TABLE oauth_clients (
    client_id text PRIMARY KEY,
    registration_method text NOT NULL CHECK (registration_method IN ('cimd', 'dcr')),
    token_endpoint_auth_method text NOT NULL CHECK (token_endpoint_auth_method = 'none'),
    client_name text NOT NULL,
    redirect_uris text[] NOT NULL,
    grant_types text[] NOT NULL DEFAULT ARRAY['authorization_code',
    'refresh_token'] CHECK (
        array_length(grant_types, 1) >= 1
        AND 'authorization_code' = ANY(grant_types)
        AND grant_types <@ ARRAY['authorization_code', 'refresh_token']
    ),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX oauth_unconsented_dcr_age ON oauth_clients (created_at) WHERE registration_method = 'dcr';

CREATE TABLE oauth_grants (
    id uuid PRIMARY KEY,
    organization_id uuid NOT NULL,
    account_id uuid NOT NULL,
    client_id text NOT NULL REFERENCES oauth_clients (client_id),
    resource text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    expires_at timestamptz NOT NULL,
    revoked_at timestamptz,
    UNIQUE (organization_id, id),
    FOREIGN KEY (organization_id, account_id) REFERENCES organization_members (organization_id, account_id)
);
CREATE INDEX oauth_live_account_grants ON oauth_grants (account_id, organization_id, id) WHERE revoked_at IS NULL;
CREATE INDEX oauth_grants_client ON oauth_grants (client_id);
CREATE INDEX oauth_grants_retention ON oauth_grants (LEAST(revoked_at, expires_at), id);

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

-- Complete foreign-key cycles after creating both tables.
ALTER TABLE organizations ADD CONSTRAINT organizations_default_workspace_fk
    FOREIGN KEY (id, default_workspace_id) REFERENCES workspaces (organization_id, id)
    DEFERRABLE INITIALLY DEFERRED;
