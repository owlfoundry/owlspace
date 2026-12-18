-- OwlSpace Core: Organization, Workspace, and Personal Space Files (PostgreSQL 17).

ALTER TABLE card_artifacts
    DROP CONSTRAINT card_artifacts_organization_id_workspace_id_path_id_versio_fkey;
ALTER TABLE space_paths
    DROP CONSTRAINT space_paths_current_version_fk;
ALTER TABLE space_file_versions
    DROP CONSTRAINT space_file_versions_organization_id_workspace_id_path_id_fkey;

ALTER TABLE space_paths
    DROP CONSTRAINT space_paths_pkey,
    DROP CONSTRAINT space_paths_organization_id_workspace_id_canonical_path_key,
    ALTER COLUMN workspace_id DROP NOT NULL,
    ADD COLUMN scope text NOT NULL DEFAULT 'workspace' CHECK (scope IN ('organization', 'workspace', 'personal')),
    ADD COLUMN owner_account_id uuid REFERENCES accounts (id),
    ADD COLUMN ns_id uuid GENERATED ALWAYS AS (coalesce(workspace_id, owner_account_id, organization_id)) STORED,
    ADD CONSTRAINT space_paths_organization_fk FOREIGN KEY (organization_id) REFERENCES organizations (id),
    ADD CONSTRAINT space_paths_namespace_check CHECK (
        (scope = 'organization' AND workspace_id IS NULL AND owner_account_id IS NULL) OR
        (scope = 'workspace' AND workspace_id IS NOT NULL AND owner_account_id IS NULL) OR
        (scope = 'personal' AND workspace_id IS NULL AND owner_account_id IS NOT NULL)
    ),
    ADD PRIMARY KEY (organization_id, scope, ns_id, path_id);

CREATE UNIQUE INDEX space_paths_organization_path ON space_paths (organization_id, canonical_path) WHERE scope = 'organization';
CREATE UNIQUE INDEX space_paths_workspace_path ON space_paths (organization_id, workspace_id, canonical_path) WHERE scope = 'workspace';
CREATE UNIQUE INDEX space_paths_personal_path ON space_paths (organization_id, owner_account_id, canonical_path) WHERE scope = 'personal';

ALTER TABLE space_file_versions
    DROP CONSTRAINT space_file_versions_pkey,
    ALTER COLUMN workspace_id DROP NOT NULL,
    ADD COLUMN scope text NOT NULL DEFAULT 'workspace' CHECK (scope IN ('organization', 'workspace', 'personal')),
    ADD COLUMN owner_account_id uuid REFERENCES accounts (id),
    ADD COLUMN ns_id uuid GENERATED ALWAYS AS (coalesce(workspace_id, owner_account_id, organization_id)) STORED,
    ADD COLUMN auth_workspace_id uuid,
    ADD CONSTRAINT space_versions_organization_fk FOREIGN KEY (organization_id) REFERENCES organizations (id),
    ADD CONSTRAINT space_versions_author_principal_fk FOREIGN KEY (organization_id, auth_workspace_id, created_by_principal_id) REFERENCES principals,
    ADD CONSTRAINT space_versions_namespace_check CHECK (
        (scope = 'organization' AND workspace_id IS NULL AND owner_account_id IS NULL) OR
        (scope = 'workspace' AND workspace_id IS NOT NULL AND owner_account_id IS NULL) OR
        (scope = 'personal' AND workspace_id IS NULL AND owner_account_id IS NOT NULL)
    ),
    ADD CONSTRAINT space_versions_author_entry_check CHECK (
        (auth_workspace_id IS NOT NULL) = (scope = 'personal' AND created_by_principal_id IS NOT NULL)
        AND (scope <> 'organization' OR created_by_principal_id IS NULL)
    ),
    ADD PRIMARY KEY (organization_id, scope, ns_id, path_id, version_id),
    ADD CONSTRAINT space_versions_path_fk FOREIGN KEY (organization_id, scope, ns_id, path_id)
        REFERENCES space_paths (organization_id, scope, ns_id, path_id) ON DELETE CASCADE,
    ADD CONSTRAINT space_versions_workspace_reference UNIQUE (organization_id, workspace_id, path_id, version_id);

-- The original path FK implied a valid Workspace; keep an explicit cascading Workspace FK.
ALTER TABLE space_file_versions ADD CONSTRAINT space_versions_workspace_fk
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id) ON DELETE CASCADE;
ALTER TABLE space_paths ADD CONSTRAINT space_paths_current_version_fk
    FOREIGN KEY (organization_id, scope, ns_id, path_id, current_version_id)
    REFERENCES space_file_versions (organization_id, scope, ns_id, path_id, version_id);
ALTER TABLE card_artifacts ADD CONSTRAINT card_artifacts_space_version_fk
    FOREIGN KEY (organization_id, workspace_id, path_id, version_id)
    REFERENCES space_file_versions (organization_id, workspace_id, path_id, version_id);

ALTER TABLE upload_intents
    ALTER COLUMN workspace_id DROP NOT NULL,
    ADD COLUMN scope text NOT NULL DEFAULT 'workspace' CHECK (scope IN ('organization', 'workspace', 'personal')),
    ADD COLUMN owner_account_id uuid REFERENCES accounts (id),
    ADD COLUMN auth_workspace_id uuid,
    ADD COLUMN auth_delivery_id uuid,
    ADD COLUMN auth_claim_generation uuid,
    ADD COLUMN source_key text,
    ADD CONSTRAINT upload_intents_organization_fk FOREIGN KEY (organization_id) REFERENCES organizations (id),
    ADD CONSTRAINT upload_intents_entry_principal_fk FOREIGN KEY (organization_id, auth_workspace_id, actor_principal_id) REFERENCES principals,
    ADD CONSTRAINT upload_intents_namespace_check CHECK (
        (scope = 'organization' AND workspace_id IS NULL AND owner_account_id IS NULL) OR
        (scope = 'workspace' AND workspace_id IS NOT NULL AND owner_account_id IS NULL) OR
        (scope = 'personal' AND workspace_id IS NULL AND owner_account_id IS NOT NULL)
    ),
    ADD CONSTRAINT upload_intents_chat_workspace_check CHECK (pool <> 'chat_files' OR scope = 'workspace'),
    ADD CONSTRAINT upload_intents_claim_entry_check CHECK (
        num_nonnulls(auth_workspace_id, auth_delivery_id, auth_claim_generation) =
            CASE WHEN scope = 'personal' AND actor_principal_id IS NOT NULL THEN 3 ELSE 0 END
        AND (scope <> 'organization' OR actor_principal_id IS NULL)
    );

DROP INDEX upload_intents_operation;
CREATE UNIQUE INDEX upload_intents_operation ON upload_intents
    (organization_id, scope, pool, operation_id, workspace_id, owner_account_id, actor_account_id, actor_principal_id) NULLS NOT DISTINCT;
CREATE INDEX upload_intents_personal_owner ON upload_intents (organization_id, owner_account_id) WHERE scope = 'personal';
DROP INDEX upload_intents_expiry;
CREATE INDEX upload_intents_expiry ON upload_intents (expires_at, organization_id, (coalesce(workspace_id, organization_id)), intent_id)
    WHERE status IN ('pending', 'publishing');

ALTER TABLE blob_gc_jobs
    ALTER COLUMN workspace_id DROP NOT NULL,
    ADD COLUMN owner_account_id uuid REFERENCES accounts (id),
    ADD CONSTRAINT blob_gc_jobs_organization_fk FOREIGN KEY (organization_id) REFERENCES organizations (id),
    ADD CONSTRAINT blob_gc_jobs_namespace_check CHECK (num_nonnulls(workspace_id, owner_account_id) <= 1);
DROP INDEX blob_gc_jobs_due;
CREATE INDEX blob_gc_jobs_due ON blob_gc_jobs
    ((GREATEST(not_before, lease_until)), organization_id, (coalesce(workspace_id, organization_id)), id);

ALTER TABLE organizations ADD COLUMN default_personal_file_quota_bytes bigint CHECK (default_personal_file_quota_bytes >= 0);
ALTER TABLE organization_members
    ADD COLUMN personal_file_quota_bytes bigint CHECK (personal_file_quota_bytes >= 0),
    ADD COLUMN personal_files_bytes bigint NOT NULL DEFAULT 0 CHECK (personal_files_bytes >= 0),
    ADD COLUMN personal_files_reserved_bytes bigint NOT NULL DEFAULT 0 CHECK (personal_files_reserved_bytes >= 0);

CREATE TABLE organization_file_usage (
    organization_id uuid PRIMARY KEY REFERENCES organizations (id) ON DELETE CASCADE,
    space_files_bytes bigint NOT NULL DEFAULT 0 CHECK (space_files_bytes >= 0),
    space_files_reserved_bytes bigint NOT NULL DEFAULT 0 CHECK (space_files_reserved_bytes >= 0),
    org_drive_bytes bigint NOT NULL DEFAULT 0 CHECK (org_drive_bytes >= 0),
    org_drive_reserved_bytes bigint NOT NULL DEFAULT 0 CHECK (org_drive_reserved_bytes >= 0)
);

INSERT INTO organization_file_usage (organization_id, space_files_bytes, space_files_reserved_bytes)
SELECT o.id, coalesce(sum(w.space_files_bytes), 0), coalesce(sum(w.space_files_reserved_bytes), 0)
FROM organizations o LEFT JOIN workspace_usage w ON w.organization_id = o.id
GROUP BY o.id;

-- The file maintenance cursor visits Workspace and Personal leaves before each Organization total.
ALTER TABLE file_maintenance_cursor
    ADD COLUMN scope_order smallint NOT NULL DEFAULT 0 CHECK (scope_order BETWEEN 0 AND 2);
