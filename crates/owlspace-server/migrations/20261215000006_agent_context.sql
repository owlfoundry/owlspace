-- OwlSpace Core: Agent context (PostgreSQL 17).

CREATE TABLE organization_instructions (
    organization_id uuid PRIMARY KEY REFERENCES organizations (id),
    instructions text NOT NULL DEFAULT '',
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp()
);

CREATE TABLE personal_instructions (
    organization_id uuid NOT NULL REFERENCES organizations (id),
    account_id uuid NOT NULL REFERENCES accounts (id),
    instructions text NOT NULL DEFAULT '',
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (organization_id, account_id)
);

CREATE TABLE memory_files (
    organization_id uuid NOT NULL REFERENCES organizations (id),
    workspace_id uuid,
    id uuid NOT NULL,
    scope text NOT NULL CHECK (scope IN ('organization', 'workspace', 'personal')),
    owner_account_id uuid REFERENCES accounts (id),
    path text NOT NULL,
    description text NOT NULL DEFAULT '',
    content text NOT NULL,
    byte_len integer NOT NULL CHECK (byte_len >= 0),
    revision bigint NOT NULL DEFAULT 1 CHECK (revision > 0),
    updated_by_account_id uuid REFERENCES accounts (id),
    updated_by_agent_id uuid,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (organization_id, id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id),
    CONSTRAINT memory_files_namespace_check CHECK (
        (scope = 'organization' AND workspace_id IS NULL AND owner_account_id IS NULL) OR
        (scope = 'workspace' AND workspace_id IS NOT NULL AND owner_account_id IS NULL) OR
        (scope = 'personal' AND workspace_id IS NULL AND owner_account_id IS NOT NULL)
    )
);
CREATE UNIQUE INDEX memory_files_workspace_paths
    ON memory_files (organization_id, workspace_id, path) WHERE scope = 'workspace';
CREATE UNIQUE INDEX memory_files_organization_paths
    ON memory_files (organization_id, path) WHERE scope = 'organization';
CREATE UNIQUE INDEX memory_files_personal_paths
    ON memory_files (organization_id, owner_account_id, path) WHERE scope = 'personal';

CREATE TABLE skills (
    organization_id uuid NOT NULL REFERENCES organizations (id),
    workspace_id uuid,
    id uuid NOT NULL,
    scope text NOT NULL CHECK (scope IN ('organization', 'workspace', 'personal')),
    owner_account_id uuid REFERENCES accounts (id),
    slug text NOT NULL,
    description text NOT NULL,
    revision bigint NOT NULL DEFAULT 1 CHECK (revision > 0),
    digest text NOT NULL CHECK (digest ~ '^[0-9a-f]{64}$'),
    total_bytes integer NOT NULL CHECK (total_bytes >= 0),
    file_count integer NOT NULL CHECK (file_count > 0),
    updated_by_account_id uuid REFERENCES accounts (id),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (organization_id, id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id),
    CONSTRAINT skills_namespace_check CHECK (
        (scope = 'organization' AND workspace_id IS NULL AND owner_account_id IS NULL) OR
        (scope = 'workspace' AND workspace_id IS NOT NULL AND owner_account_id IS NULL) OR
        (scope = 'personal' AND workspace_id IS NULL AND owner_account_id IS NOT NULL)
    )
);
CREATE UNIQUE INDEX skills_workspace_slugs ON skills (organization_id, workspace_id, slug) WHERE scope = 'workspace';
CREATE UNIQUE INDEX skills_organization_slugs ON skills (organization_id, slug) WHERE scope = 'organization';
CREATE UNIQUE INDEX skills_personal_slugs ON skills (organization_id, owner_account_id, slug) WHERE scope = 'personal';

CREATE TABLE skill_files (
    organization_id uuid NOT NULL,
    skill_id uuid NOT NULL,
    path text NOT NULL,
    content bytea NOT NULL,
    byte_len integer NOT NULL CHECK (byte_len >= 0),
    sha256 text NOT NULL CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    PRIMARY KEY (organization_id, skill_id, path),
    FOREIGN KEY (organization_id, skill_id) REFERENCES skills (organization_id, id) ON DELETE CASCADE
);
