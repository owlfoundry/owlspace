CREATE TABLE workspace_personal_instructions (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    account_id uuid NOT NULL REFERENCES accounts (id),
    instructions text NOT NULL DEFAULT '',
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (organization_id, workspace_id, account_id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id)
);

CREATE TABLE memory_files (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    id uuid NOT NULL,
    scope text NOT NULL CHECK (scope IN ('workspace', 'personal')),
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
    PRIMARY KEY (organization_id, workspace_id, id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id),
    CHECK ((scope = 'workspace') = (owner_account_id IS NULL))
);

CREATE UNIQUE INDEX memory_files_workspace_paths
    ON memory_files (organization_id, workspace_id, path) WHERE scope = 'workspace';
CREATE UNIQUE INDEX memory_files_personal_paths
    ON memory_files (organization_id, workspace_id, owner_account_id, path) WHERE scope = 'personal';
