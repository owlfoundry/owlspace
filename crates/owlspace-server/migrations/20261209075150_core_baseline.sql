-- OwlSpace Core baseline for PostgreSQL 17.

-- Accounts, organizations, workspace authority, and audit

CREATE TABLE accounts (
    id uuid PRIMARY KEY,
    email text CHECK (email IS NULL OR (email <> '' AND email = lower(btrim(email)))),
    display_name text NOT NULL CHECK (display_name <> ''),
    status text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'disabled'))
);

CREATE INDEX accounts_email_idx ON accounts (email) WHERE email IS NOT NULL;

CREATE TABLE organizations (
    id uuid PRIMARY KEY,
    kind text NOT NULL CHECK (kind IN ('fixed', 'team')),
    name text NOT NULL CHECK (name <> ''),
    default_workspace_id uuid NOT NULL
);

CREATE UNIQUE INDEX organizations_fixed_idx ON organizations (kind) WHERE kind = 'fixed';

CREATE TABLE organization_members (
    organization_id uuid NOT NULL REFERENCES organizations (id),
    account_id uuid NOT NULL REFERENCES accounts (id),
    role text NOT NULL CHECK (role IN ('owner', 'admin', 'member', 'viewer')),
    active boolean NOT NULL DEFAULT true,
    PRIMARY KEY (organization_id, account_id)
);

CREATE TABLE workspaces (
    organization_id uuid NOT NULL REFERENCES organizations (id),
    id uuid NOT NULL,
    name text NOT NULL CHECK (name <> ''),
    default_access text NOT NULL DEFAULT 'write' CHECK (default_access IN ('write', 'read', 'none')),
    status text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'archived', 'deleted')),
    instructions text NOT NULL DEFAULT '' CHECK (char_length(instructions) <= 16000),
    default_project_id uuid,
    PRIMARY KEY (organization_id, id),
    UNIQUE (id)
);

ALTER TABLE organizations ADD CONSTRAINT organizations_default_workspace_fk
    FOREIGN KEY (id, default_workspace_id) REFERENCES workspaces (organization_id, id)
    DEFERRABLE INITIALLY DEFERRED;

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
    UNIQUE NULLS NOT DISTINCT (organization_id, workspace_id, actor_account_id, actor_principal_id, operation, key),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id),
    FOREIGN KEY (organization_id, actor_account_id) REFERENCES organization_members (organization_id, account_id),
    FOREIGN KEY (organization_id, workspace_id, actor_principal_id) REFERENCES principals (organization_id, workspace_id, id),
    CHECK ((workspace_id IS NULL AND actor_account_id IS NOT NULL AND actor_principal_id IS NULL)
        OR (workspace_id IS NOT NULL AND ((actor_account_id IS NOT NULL) <> (actor_principal_id IS NOT NULL))))
);

CREATE INDEX idempotency_records_expiry ON idempotency_records (expires_at);

-- Core only appends events. Targets are historical identifiers, not live grants.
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
    CHECK ((workspace_id IS NULL AND actor_account_id IS NOT NULL AND actor_principal_id IS NULL)
        OR (workspace_id IS NOT NULL AND ((actor_account_id IS NOT NULL) <> (actor_principal_id IS NOT NULL))))
);
CREATE INDEX audit_events_scope_idx ON audit_events (organization_id, workspace_id, occurred_at, id);

-- Human credentials, sessions, and identity projections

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
CREATE INDEX webhook_receipts_received_at ON webhook_receipts (received_at);

-- Machine fleet, agents, and workspace projects

CREATE TABLE machines (
    organization_id uuid NOT NULL,
    id uuid NOT NULL,
    owner_account_id uuid NOT NULL,
    installation_id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('local_daemon', 'managed_service')),
    name text NOT NULL CHECK (char_length(btrim(name)) BETWEEN 1 AND 128),
    credential_version bigint NOT NULL DEFAULT 1 CHECK (credential_version > 0),
    binding_version bigint NOT NULL DEFAULT 0 CHECK (binding_version >= 0),
    acked_binding_version bigint NOT NULL DEFAULT 0 CHECK (acked_binding_version BETWEEN 0 AND binding_version),
    binding_retry_at timestamptz,
    binding_lease_until timestamptz,
    PRIMARY KEY (organization_id, id),
    UNIQUE (organization_id, installation_id),
    UNIQUE (organization_id, id, owner_account_id),
    FOREIGN KEY (organization_id, owner_account_id) REFERENCES organization_members (organization_id, account_id),
    -- Pending bindings can sleep without a routable connection until ws_open.
    CONSTRAINT machines_binding_deadline_pending CHECK (binding_retry_at IS NULL OR binding_version > acked_binding_version),
    CONSTRAINT machines_binding_lease_deadline CHECK (binding_lease_until IS NULL OR binding_retry_at IS NOT NULL)
);
CREATE INDEX machines_binding_retry ON machines (binding_retry_at) WHERE binding_retry_at IS NOT NULL;
CREATE INDEX machines_binding_attempt ON machines (COALESCE(binding_lease_until, binding_retry_at))
    WHERE binding_version > acked_binding_version;

CREATE TABLE workspace_machines (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    machine_id uuid NOT NULL,
    detached_at timestamptz,
    default_agent_id uuid,
    instructions text NOT NULL DEFAULT '' CHECK (char_length(instructions) <= 16000),
    PRIMARY KEY (organization_id, workspace_id, machine_id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id),
    FOREIGN KEY (organization_id, machine_id) REFERENCES machines (organization_id, id),
    CHECK (detached_at IS NULL OR default_agent_id IS NULL)
);
CREATE INDEX workspace_machines_machine ON workspace_machines (organization_id, machine_id, workspace_id);

CREATE TABLE agents (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    machine_id uuid NOT NULL,
    owner_account_id uuid NOT NULL,
    name text NOT NULL CHECK (char_length(btrim(name)) BETWEEN 1 AND 128),
    instructions text NOT NULL DEFAULT '' CHECK (char_length(instructions) <= 16000),
    delivery_purposes text[] NOT NULL CHECK (
        cardinality(delivery_purposes) BETWEEN 1 AND 3 AND array_ndims(delivery_purposes) = 1
        AND delivery_purposes <@ ARRAY['work', 'attention', 'automation']::text[]
        AND cardinality(delivery_purposes) = (('work' = ANY(delivery_purposes))::integer
            + ('attention' = ANY(delivery_purposes))::integer + ('automation' = ANY(delivery_purposes))::integer)
    ),
    permissions text[] NOT NULL CHECK (permissions <@ ARRAY['read', 'write', 'automation_write', 'dispatch']::text[]),
    credential_version bigint NOT NULL DEFAULT 1 CHECK (credential_version > 0),
    removed_at timestamptz,
    PRIMARY KEY (organization_id, workspace_id, id),
    UNIQUE (organization_id, workspace_id, machine_id, id),
    FOREIGN KEY (organization_id, workspace_id, machine_id) REFERENCES workspace_machines (organization_id, workspace_id, machine_id),
    FOREIGN KEY (organization_id, machine_id, owner_account_id) REFERENCES machines (organization_id, id, owner_account_id)
);
ALTER TABLE workspace_machines ADD CONSTRAINT workspace_machines_default_agent_fk
    FOREIGN KEY (organization_id, workspace_id, machine_id, default_agent_id)
    REFERENCES agents (organization_id, workspace_id, machine_id, id);

ALTER TABLE principals ADD CONSTRAINT principals_agent_fk
    FOREIGN KEY (organization_id, workspace_id, agent_id) REFERENCES agents (organization_id, workspace_id, id);
ALTER TABLE agents ADD CONSTRAINT agents_principal_fk
    FOREIGN KEY (organization_id, workspace_id, id) REFERENCES principals (organization_id, workspace_id, agent_id)
    DEFERRABLE INITIALLY DEFERRED;

CREATE TABLE machine_credentials (
    id uuid PRIMARY KEY,
    organization_id uuid NOT NULL,
    machine_id uuid NOT NULL,
    verifier bytea NOT NULL CHECK (octet_length(verifier) = 32),
    credential_version bigint NOT NULL CHECK (credential_version > 0),
    revoked_at timestamptz,
    UNIQUE (organization_id, machine_id, credential_version),
    FOREIGN KEY (organization_id, machine_id) REFERENCES machines (organization_id, id)
);
CREATE UNIQUE INDEX machine_credentials_active ON machine_credentials (organization_id, machine_id) WHERE revoked_at IS NULL;

CREATE TABLE agent_credentials (
    id uuid PRIMARY KEY,
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    agent_id uuid NOT NULL,
    verifier bytea NOT NULL CHECK (octet_length(verifier) = 32),
    credential_version bigint NOT NULL CHECK (credential_version > 0),
    revoked_at timestamptz,
    UNIQUE (organization_id, workspace_id, agent_id, credential_version),
    FOREIGN KEY (organization_id, workspace_id, agent_id) REFERENCES agents (organization_id, workspace_id, id)
);
CREATE UNIQUE INDEX agent_credentials_active ON agent_credentials (organization_id, workspace_id, agent_id) WHERE revoked_at IS NULL;

CREATE TABLE enrollments (
    id uuid PRIMARY KEY,
    organization_id uuid NOT NULL,
    account_id uuid NOT NULL,
    recovery_machine_id uuid,
    kind text NOT NULL CHECK (kind IN ('local_daemon', 'managed_service')),
    verifier bytea NOT NULL CHECK (octet_length(verifier) = 32),
    expires_at timestamptz NOT NULL,
    consumed_at timestamptz,
    UNIQUE (organization_id, id),
    FOREIGN KEY (organization_id, account_id) REFERENCES organization_members (organization_id, account_id),
    FOREIGN KEY (organization_id, recovery_machine_id, account_id) REFERENCES machines (organization_id, id, owner_account_id)
);
CREATE INDEX enrollments_expiry ON enrollments (expires_at);

CREATE TABLE enrollment_workspaces (
    organization_id uuid NOT NULL,
    enrollment_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    PRIMARY KEY (organization_id, enrollment_id, workspace_id),
    FOREIGN KEY (organization_id, enrollment_id) REFERENCES enrollments (organization_id, id) ON DELETE CASCADE,
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id)
);

CREATE TABLE group_machines (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    group_id uuid NOT NULL,
    machine_id uuid NOT NULL,
    automatic boolean NOT NULL DEFAULT false,
    PRIMARY KEY (organization_id, workspace_id, group_id, machine_id),
    FOREIGN KEY (organization_id, workspace_id, group_id) REFERENCES groups (organization_id, workspace_id, id),
    FOREIGN KEY (organization_id, workspace_id, machine_id) REFERENCES workspace_machines (organization_id, workspace_id, machine_id)
);
CREATE INDEX group_machines_binding ON group_machines (organization_id, workspace_id, machine_id);

CREATE TABLE machine_project_directories (
    organization_id uuid NOT NULL,
    machine_id uuid NOT NULL,
    path text NOT NULL CHECK (char_length(btrim(path)) BETWEEN 1 AND 2048),
    name text NOT NULL CHECK (char_length(btrim(name)) BETWEEN 1 AND 128),
    slot smallint NOT NULL CHECK (slot BETWEEN 1 AND 64),
    PRIMARY KEY (organization_id, machine_id, path),
    UNIQUE (organization_id, machine_id, slot),
    FOREIGN KEY (organization_id, machine_id) REFERENCES machines (organization_id, id)
);

CREATE TABLE workspace_projects (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    name text NOT NULL CHECK (char_length(btrim(name)) BETWEEN 1 AND 128),
    PRIMARY KEY (organization_id, workspace_id, id),
    UNIQUE (organization_id, workspace_id, name),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id)
);
ALTER TABLE workspaces ADD CONSTRAINT workspaces_default_project_fk
    FOREIGN KEY (organization_id, id, default_project_id) REFERENCES workspace_projects (organization_id, workspace_id, id);

-- Keep a configured path when the daemon temporarily stops reporting it; the daemon
-- checks availability at resolution. Core requires a reported path when setting it.
CREATE TABLE workspace_project_machines (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    project_id uuid NOT NULL,
    machine_id uuid NOT NULL,
    path text NOT NULL CHECK (char_length(btrim(path)) BETWEEN 1 AND 2048),
    PRIMARY KEY (organization_id, workspace_id, project_id, machine_id),
    FOREIGN KEY (organization_id, workspace_id, project_id) REFERENCES workspace_projects (organization_id, workspace_id, id),
    FOREIGN KEY (organization_id, workspace_id, machine_id) REFERENCES workspace_machines (organization_id, workspace_id, machine_id)
);
CREATE INDEX workspace_project_machines_binding ON workspace_project_machines (organization_id, workspace_id, machine_id);

-- Gateway WebSocket connection registry

CREATE SEQUENCE ws_connection_epoch AS bigint MAXVALUE 9007199254740991;

CREATE TABLE ws_connections (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('browser', 'machine')),
    principal_id text NOT NULL,
    machine_id uuid,
    account_id uuid,
    bff_session_id uuid,
    credential_version bigint,
    daemon_generation uuid,
    gateway_url text NOT NULL,
    connection_epoch bigint PRIMARY KEY DEFAULT nextval('ws_connection_epoch'),
    state text NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'open')),
    authority_expires_at timestamptz,
    pending_expires_at timestamptz NOT NULL DEFAULT clock_timestamp() + interval '30 seconds',
    kick_requested_at timestamptz,
    kick_retry_at timestamptz,
    kick_lease_until timestamptz,
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id),
    FOREIGN KEY (organization_id, machine_id) REFERENCES machines (organization_id, id),
    -- Binding and session rows can disappear before the Gateway acknowledges a kick.
    CHECK (
        (kind = 'browser' AND machine_id IS NULL AND credential_version IS NULL AND daemon_generation IS NULL
            AND account_id IS NOT NULL AND bff_session_id IS NOT NULL AND authority_expires_at IS NOT NULL)
        OR (kind = 'machine' AND machine_id IS NOT NULL AND credential_version IS NOT NULL AND daemon_generation IS NOT NULL
            AND account_id IS NULL AND bff_session_id IS NULL AND authority_expires_at IS NULL)
    ),
    CHECK ((kick_requested_at IS NULL) = (kick_retry_at IS NULL)),
    CHECK (kick_lease_until IS NULL OR kick_requested_at IS NOT NULL)
);

CREATE INDEX ws_connections_browser_account ON ws_connections (account_id, organization_id, workspace_id)
    WHERE kind = 'browser' AND kick_requested_at IS NULL;
CREATE INDEX ws_connections_browser_session ON ws_connections (bff_session_id)
    WHERE kind = 'browser' AND kick_requested_at IS NULL;
CREATE INDEX ws_connections_browser_recipients ON ws_connections (organization_id, workspace_id, principal_id)
    WHERE kind = 'browser' AND state = 'open' AND kick_requested_at IS NULL;
CREATE INDEX ws_connections_machine ON ws_connections (organization_id, machine_id, workspace_id, connection_epoch DESC)
    WHERE kind = 'machine' AND kick_requested_at IS NULL;
CREATE UNIQUE INDEX ws_connections_one_live_machine ON ws_connections (organization_id, workspace_id, machine_id)
    WHERE kind = 'machine' AND state = 'open' AND kick_requested_at IS NULL;
CREATE INDEX ws_connections_due_kicks ON ws_connections (COALESCE(kick_lease_until, kick_retry_at))
    WHERE kick_requested_at IS NOT NULL;
CREATE INDEX ws_connections_expired_pending ON ws_connections (pending_expires_at)
    WHERE state = 'pending' AND kick_requested_at IS NULL;
CREATE INDEX ws_connections_expired_authority ON ws_connections (authority_expires_at)
    WHERE kick_requested_at IS NULL AND authority_expires_at IS NOT NULL;
