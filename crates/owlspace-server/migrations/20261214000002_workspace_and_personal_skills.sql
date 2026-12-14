CREATE TABLE skills (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    scope text NOT NULL CHECK (scope IN ('workspace', 'personal')),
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
    PRIMARY KEY (organization_id, workspace_id, id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id),
    CHECK ((scope = 'workspace') = (owner_account_id IS NULL))
);

CREATE UNIQUE INDEX skills_workspace_slugs ON skills (organization_id, workspace_id, slug) WHERE scope = 'workspace';
CREATE UNIQUE INDEX skills_personal_slugs ON skills (organization_id, workspace_id, owner_account_id, slug) WHERE scope = 'personal';

CREATE TABLE skill_files (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    skill_id uuid NOT NULL,
    path text NOT NULL,
    content bytea NOT NULL,
    byte_len integer NOT NULL CHECK (byte_len >= 0),
    sha256 text NOT NULL CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    PRIMARY KEY (organization_id, workspace_id, skill_id, path),
    FOREIGN KEY (organization_id, workspace_id, skill_id) REFERENCES skills (organization_id, workspace_id, id) ON DELETE CASCADE
);
