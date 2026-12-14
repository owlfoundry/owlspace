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

INSERT INTO personal_instructions (organization_id, account_id, instructions, updated_at)
SELECT DISTINCT ON (organization_id, account_id) organization_id, account_id, instructions, updated_at
FROM workspace_personal_instructions
ORDER BY organization_id, account_id, updated_at DESC, workspace_id;
DROP TABLE workspace_personal_instructions;

-- Revisions were local to the former Workspace path. Fence all stale writers when merging it.
WITH ranked AS (
    SELECT organization_id, workspace_id, id,
           row_number() OVER (namespace ORDER BY updated_at DESC, workspace_id, id) AS position,
           count(*) OVER namespace AS copies,
           max(revision) OVER namespace AS max_revision
    FROM memory_files WHERE scope = 'personal'
    WINDOW namespace AS (PARTITION BY organization_id, owner_account_id, path)
), kept AS (
    UPDATE memory_files f SET revision = r.max_revision + 1 FROM ranked r
    WHERE (f.organization_id, f.workspace_id, f.id) = (r.organization_id, r.workspace_id, r.id)
      AND r.position = 1 AND r.copies > 1
)
DELETE FROM memory_files f USING ranked r
WHERE (f.organization_id, f.workspace_id, f.id) = (r.organization_id, r.workspace_id, r.id)
  AND r.position > 1;

ALTER TABLE memory_files
    DROP CONSTRAINT memory_files_pkey,
    DROP CONSTRAINT memory_files_scope_check,
    DROP CONSTRAINT memory_files_check,
    ALTER COLUMN workspace_id DROP NOT NULL,
    ADD PRIMARY KEY (organization_id, id),
    ADD FOREIGN KEY (organization_id) REFERENCES organizations (id),
    ADD CONSTRAINT memory_files_scope_check CHECK (scope IN ('organization', 'workspace', 'personal'));
DROP INDEX memory_files_personal_paths;
UPDATE memory_files SET workspace_id = NULL WHERE scope = 'personal';
ALTER TABLE memory_files ADD CONSTRAINT memory_files_namespace_check CHECK (
    (scope = 'organization' AND workspace_id IS NULL AND owner_account_id IS NULL) OR
    (scope = 'workspace' AND workspace_id IS NOT NULL AND owner_account_id IS NULL) OR
    (scope = 'personal' AND workspace_id IS NULL AND owner_account_id IS NOT NULL)
);
CREATE UNIQUE INDEX memory_files_organization_paths
    ON memory_files (organization_id, path) WHERE scope = 'organization';
CREATE UNIQUE INDEX memory_files_personal_paths
    ON memory_files (organization_id, owner_account_id, path) WHERE scope = 'personal';

-- Delete duplicate packages while their original foreign key still cascades to files.
WITH ranked AS (
    SELECT organization_id, workspace_id, id,
           row_number() OVER (PARTITION BY organization_id, owner_account_id, slug
                              ORDER BY updated_at DESC, workspace_id, id) AS position
    FROM skills WHERE scope = 'personal'
)
DELETE FROM skills s USING ranked r
WHERE (s.organization_id, s.workspace_id, s.id) = (r.organization_id, r.workspace_id, r.id)
  AND r.position > 1;

ALTER TABLE skill_files
    DROP CONSTRAINT skill_files_organization_id_workspace_id_skill_id_fkey,
    DROP CONSTRAINT skill_files_pkey,
    DROP COLUMN workspace_id,
    ADD PRIMARY KEY (organization_id, skill_id, path);
ALTER TABLE skills
    DROP CONSTRAINT skills_pkey,
    DROP CONSTRAINT skills_scope_check,
    DROP CONSTRAINT skills_check,
    ALTER COLUMN workspace_id DROP NOT NULL,
    ADD PRIMARY KEY (organization_id, id),
    ADD FOREIGN KEY (organization_id) REFERENCES organizations (id),
    ADD CONSTRAINT skills_scope_check CHECK (scope IN ('organization', 'workspace', 'personal'));
DROP INDEX skills_personal_slugs;
UPDATE skills SET workspace_id = NULL WHERE scope = 'personal';
ALTER TABLE skills ADD CONSTRAINT skills_namespace_check CHECK (
    (scope = 'organization' AND workspace_id IS NULL AND owner_account_id IS NULL) OR
    (scope = 'workspace' AND workspace_id IS NOT NULL AND owner_account_id IS NULL) OR
    (scope = 'personal' AND workspace_id IS NULL AND owner_account_id IS NOT NULL)
);
ALTER TABLE skill_files ADD FOREIGN KEY (organization_id, skill_id)
    REFERENCES skills (organization_id, id) ON DELETE CASCADE;
CREATE UNIQUE INDEX skills_organization_slugs ON skills (organization_id, slug) WHERE scope = 'organization';
CREATE UNIQUE INDEX skills_personal_slugs ON skills (organization_id, owner_account_id, slug) WHERE scope = 'personal';
