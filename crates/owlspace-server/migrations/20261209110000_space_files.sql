CREATE TABLE workspace_usage (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    space_files_bytes bigint NOT NULL DEFAULT 0 CHECK (space_files_bytes >= 0),
    space_files_reserved_bytes bigint NOT NULL DEFAULT 0 CHECK (space_files_reserved_bytes >= 0),
    chat_files_bytes bigint NOT NULL DEFAULT 0 CHECK (chat_files_bytes >= 0),
    chat_files_reserved_bytes bigint NOT NULL DEFAULT 0 CHECK (chat_files_reserved_bytes >= 0),
    PRIMARY KEY (organization_id, workspace_id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id) ON DELETE CASCADE
);

INSERT INTO workspace_usage (organization_id, workspace_id)
SELECT organization_id, id FROM workspaces;

CREATE TABLE space_paths (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    path_id uuid NOT NULL,
    canonical_path text NOT NULL,
    revision bigint NOT NULL DEFAULT 0 CHECK (revision >= 0),
    current_version_id uuid,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (organization_id, workspace_id, path_id),
    UNIQUE (organization_id, workspace_id, canonical_path),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id) ON DELETE CASCADE
);

CREATE TABLE space_file_versions (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    path_id uuid NOT NULL,
    version_id uuid NOT NULL,
    storage_key text NOT NULL UNIQUE,
    size_bytes bigint NOT NULL CHECK (size_bytes >= 0),
    sha256 text NOT NULL CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    content_type text NOT NULL,
    created_by_account_id uuid REFERENCES accounts (id),
    created_by_principal_id uuid,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    retirement_requested_at timestamptz,
    deleted_at timestamptz,
    read_pinned_until timestamptz,
    PRIMARY KEY (organization_id, workspace_id, path_id, version_id),
    FOREIGN KEY (organization_id, workspace_id, path_id) REFERENCES space_paths ON DELETE CASCADE,
    FOREIGN KEY (organization_id, workspace_id, created_by_principal_id) REFERENCES principals,
    CHECK (created_by_account_id IS NOT NULL OR created_by_principal_id IS NOT NULL)
);

ALTER TABLE space_paths ADD CONSTRAINT space_paths_current_version_fk
    FOREIGN KEY (organization_id, workspace_id, path_id, current_version_id)
    REFERENCES space_file_versions (organization_id, workspace_id, path_id, version_id);

CREATE TABLE upload_intents (
    intent_id uuid PRIMARY KEY,
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    pool text NOT NULL CHECK (pool IN ('space_files', 'chat_files')),
    actor_account_id uuid REFERENCES accounts (id),
    actor_principal_id uuid,
    operation_id text NOT NULL,
    owner_operation_id text,
    canonical_path text,
    expected_revision bigint CHECK (expected_revision >= 0),
    content_type text NOT NULL,
    declared_size_bytes bigint NOT NULL CHECK (declared_size_bytes >= 0),
    declared_sha256 text NOT NULL CHECK (declared_sha256 ~ '^[0-9a-f]{64}$'),
    stage_key text NOT NULL UNIQUE,
    candidate_key text UNIQUE,
    status text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'publishing', 'completed', 'cancelled', 'expired', 'failed')),
    claim_generation bigint NOT NULL DEFAULT 0 CHECK (claim_generation >= 0),
    expires_at timestamptz NOT NULL,
    admitted_at timestamptz,
    result_version_id uuid,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id) ON DELETE CASCADE,
    FOREIGN KEY (organization_id, workspace_id, actor_principal_id) REFERENCES principals,
    CHECK (num_nonnulls(actor_account_id, actor_principal_id) = 1),
    CHECK ((pool = 'space_files' AND canonical_path IS NOT NULL AND expected_revision IS NOT NULL AND owner_operation_id IS NULL)
        OR (pool = 'chat_files' AND canonical_path IS NULL AND expected_revision IS NULL AND owner_operation_id IS NOT NULL))
);

CREATE INDEX upload_intents_expiry ON upload_intents (expires_at, intent_id)
    WHERE status IN ('pending', 'publishing');
CREATE INDEX upload_intents_workspace ON upload_intents (organization_id, workspace_id, pool, created_at);
CREATE UNIQUE INDEX upload_intents_operation ON upload_intents
    (organization_id, workspace_id, pool, actor_account_id, actor_principal_id, operation_id) NULLS NOT DISTINCT;

CREATE TABLE blob_gc_jobs (
    storage_key text PRIMARY KEY,
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    not_before timestamptz NOT NULL,
    lease_until timestamptz,
    recheck_at timestamptz,
    attempts integer NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    last_error text,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id) ON DELETE CASCADE
);

CREATE INDEX blob_gc_jobs_due ON blob_gc_jobs (not_before, storage_key);
