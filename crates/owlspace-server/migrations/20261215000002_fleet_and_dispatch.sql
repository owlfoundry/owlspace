-- OwlSpace Core: Machines, Agents, project routing, and carriers (PostgreSQL 17).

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
    observed_runtime_capabilities jsonb,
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
    instructions text NOT NULL DEFAULT '' CHECK (char_length(instructions) <= 32000),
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
    instructions text NOT NULL DEFAULT '' CHECK (char_length(instructions) <= 32000),
    delivery_purposes text[] NOT NULL CHECK (
        cardinality(delivery_purposes) BETWEEN 0 AND 3
        AND (cardinality(delivery_purposes) = 0 OR array_ndims(delivery_purposes) = 1)
        AND delivery_purposes <@ ARRAY['work', 'attention', 'automation']::text[]
        AND cardinality(delivery_purposes) = (('work' = ANY(delivery_purposes))::integer
            + ('attention' = ANY(delivery_purposes))::integer + ('automation' = ANY(delivery_purposes))::integer)
    ),
    permissions text[] NOT NULL CHECK (permissions <@ ARRAY['read', 'write', 'automation_write', 'dispatch']::text[]),
    credential_version bigint NOT NULL DEFAULT 1 CHECK (credential_version > 0),
    removed_at timestamptz,
    desired_runtime_config jsonb,
    observed_runtime_state jsonb,
    PRIMARY KEY (organization_id, workspace_id, id),
    UNIQUE (organization_id, workspace_id, machine_id, id),
    FOREIGN KEY (organization_id, workspace_id, machine_id) REFERENCES workspace_machines (organization_id, workspace_id, machine_id),
    FOREIGN KEY (organization_id, machine_id, owner_account_id) REFERENCES machines (organization_id, id, owner_account_id),
    CONSTRAINT agents_principal_fk
    FOREIGN KEY (organization_id, workspace_id, id) REFERENCES principals (organization_id, workspace_id, agent_id)
    DEFERRABLE INITIALLY DEFERRED
);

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

CREATE TABLE agent_connect_codes (
    code_hash bytea PRIMARY KEY CHECK (octet_length(code_hash) = 32),
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    machine_id uuid NOT NULL,
    agent_id uuid NOT NULL,
    issued_by_account_id uuid NOT NULL REFERENCES accounts (id),
    expires_at timestamptz NOT NULL,
    consumed_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    FOREIGN KEY (organization_id, workspace_id, machine_id, agent_id)
        REFERENCES agents (organization_id, workspace_id, machine_id, id)
);
CREATE INDEX agent_connect_codes_agent ON agent_connect_codes (organization_id, workspace_id, machine_id, agent_id);
CREATE INDEX agent_connect_codes_expiry ON agent_connect_codes (expires_at);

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
    path text NOT NULL CHECK (char_length(btrim(path)) > 0 AND octet_length(path) <= 2048),
    name text NOT NULL CHECK (char_length(btrim(name)) BETWEEN 1 AND 128),
    slot smallint NOT NULL CHECK (slot >= 1),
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

-- Keep a configured path when the daemon temporarily stops reporting it;
-- project routing checks the current reported directories.
CREATE TABLE workspace_project_machines (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    project_id uuid NOT NULL,
    machine_id uuid NOT NULL,
    path text NOT NULL CHECK (char_length(btrim(path)) > 0 AND octet_length(path) <= 2048),
    PRIMARY KEY (organization_id, workspace_id, project_id, machine_id),
    FOREIGN KEY (organization_id, workspace_id, project_id) REFERENCES workspace_projects (organization_id, workspace_id, id),
    FOREIGN KEY (organization_id, workspace_id, machine_id) REFERENCES workspace_machines (organization_id, workspace_id, machine_id)
);
CREATE INDEX workspace_project_machines_binding ON workspace_project_machines (organization_id, workspace_id, machine_id);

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

-- Complete foreign-key cycles after creating both tables.
ALTER TABLE workspace_machines ADD CONSTRAINT workspace_machines_default_agent_fk
    FOREIGN KEY (organization_id, workspace_id, machine_id, default_agent_id)
    REFERENCES agents (organization_id, workspace_id, machine_id, id);
ALTER TABLE principals ADD CONSTRAINT principals_agent_fk
    FOREIGN KEY (organization_id, workspace_id, agent_id) REFERENCES agents (organization_id, workspace_id, id);
ALTER TABLE workspaces ADD CONSTRAINT workspaces_default_project_fk
    FOREIGN KEY (organization_id, id, default_project_id) REFERENCES workspace_projects (organization_id, workspace_id, id);
