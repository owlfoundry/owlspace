CREATE TABLE accounts (
    id uuid PRIMARY KEY,
    email text NOT NULL UNIQUE CHECK (email <> '' AND email = lower(btrim(email))),
    display_name text NOT NULL CHECK (display_name <> ''),
    status text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'disabled'))
);

CREATE TABLE organizations (
    id uuid PRIMARY KEY,
    kind text NOT NULL CHECK (kind IN ('fixed', 'personal', 'team')),
    name text NOT NULL CHECK (name <> ''),
    personal_owner_account_id uuid REFERENCES accounts (id),
    default_workspace_id uuid NOT NULL,
    CHECK ((kind = 'personal') = (personal_owner_account_id IS NOT NULL))
);

CREATE UNIQUE INDEX organizations_fixed_idx ON organizations (kind) WHERE kind = 'fixed';
CREATE UNIQUE INDEX organizations_personal_owner_idx ON organizations (personal_owner_account_id)
    WHERE kind = 'personal';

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
    visibility text NOT NULL CHECK (visibility IN ('open', 'restricted')),
    status text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'archived', 'deleted')),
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
    PRIMARY KEY (organization_id, workspace_id, id),
    UNIQUE (organization_id, workspace_id, member_id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id),
    FOREIGN KEY (organization_id, workspace_id, member_id) REFERENCES members (organization_id, workspace_id, id),
    CONSTRAINT principals_target CHECK (kind = 'member' AND member_id IS NOT NULL)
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

-- Group role bundles grant Workspace data access only. Human administration uses the Member role.
CREATE TABLE role_grants (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    group_id uuid NOT NULL,
    role text NOT NULL CHECK (role IN ('viewer', 'member')),
    PRIMARY KEY (organization_id, workspace_id, group_id),
    FOREIGN KEY (organization_id, workspace_id, group_id) REFERENCES groups (organization_id, workspace_id, id)
);

-- The only available resource target is the Workspace itself. Add scoped references
-- for narrower targets when those resource tables exist.
CREATE TABLE resource_grants (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    group_id uuid NOT NULL,
    access text NOT NULL CHECK (access IN ('read', 'write')),
    PRIMARY KEY (organization_id, workspace_id, group_id),
    FOREIGN KEY (organization_id, workspace_id, group_id) REFERENCES groups (organization_id, workspace_id, id)
);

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
    FOREIGN KEY (organization_id, actor_account_id) REFERENCES organization_members (organization_id, account_id),
    FOREIGN KEY (organization_id, workspace_id, actor_principal_id) REFERENCES principals (organization_id, workspace_id, id),
    CHECK ((workspace_id IS NULL AND actor_account_id IS NOT NULL AND actor_principal_id IS NULL)
        OR (workspace_id IS NOT NULL AND actor_account_id IS NULL AND actor_principal_id IS NOT NULL))
);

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
    FOREIGN KEY (organization_id, actor_account_id) REFERENCES organization_members (organization_id, account_id),
    FOREIGN KEY (organization_id, workspace_id, actor_principal_id) REFERENCES principals (organization_id, workspace_id, id),
    CHECK ((workspace_id IS NULL AND actor_account_id IS NOT NULL AND actor_principal_id IS NULL)
        OR (workspace_id IS NOT NULL AND actor_account_id IS NULL AND actor_principal_id IS NOT NULL))
);
CREATE INDEX audit_events_scope_idx ON audit_events (organization_id, workspace_id, occurred_at, id);
