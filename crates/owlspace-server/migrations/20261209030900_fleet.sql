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
    PRIMARY KEY (organization_id, id),
    UNIQUE (organization_id, installation_id),
    UNIQUE (organization_id, id, owner_account_id),
    FOREIGN KEY (organization_id, owner_account_id) REFERENCES organization_members (organization_id, account_id),
    CHECK ((binding_retry_at IS NOT NULL) = (binding_version > acked_binding_version))
);
CREATE INDEX machines_binding_retry ON machines (binding_retry_at) WHERE binding_retry_at IS NOT NULL;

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

ALTER TABLE principals ADD COLUMN agent_id uuid;
ALTER TABLE principals DROP CONSTRAINT principals_target;
ALTER TABLE principals ADD CONSTRAINT principals_target CHECK (
    (kind = 'member' AND member_id IS NOT NULL AND agent_id IS NULL)
    OR (kind = 'agent' AND member_id IS NULL AND agent_id IS NOT NULL AND agent_id = id)
);
ALTER TABLE principals ADD CONSTRAINT principals_agent_fk
    FOREIGN KEY (organization_id, workspace_id, agent_id) REFERENCES agents (organization_id, workspace_id, id);
ALTER TABLE principals ADD CONSTRAINT principals_agent_unique UNIQUE (organization_id, workspace_id, agent_id);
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
ALTER TABLE workspaces
    ADD COLUMN instructions text NOT NULL DEFAULT '' CHECK (char_length(instructions) <= 16000),
    ADD COLUMN default_project_id uuid,
    ADD CONSTRAINT workspaces_default_project_fk FOREIGN KEY (organization_id, id, default_project_id)
        REFERENCES workspace_projects (organization_id, workspace_id, id);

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
