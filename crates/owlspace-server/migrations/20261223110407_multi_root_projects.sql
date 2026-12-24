ALTER TABLE workspace_projects
    ADD COLUMN primary_root_id uuid,
    ADD COLUMN revision bigint NOT NULL DEFAULT 1 CHECK (revision BETWEEN 1 AND 9007199254740991);

CREATE TABLE workspace_project_roots (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    project_id uuid NOT NULL,
    id uuid NOT NULL,
    logical_name text NOT NULL CHECK (char_length(btrim(logical_name)) BETWEEN 1 AND 128),
    match_name text NOT NULL CHECK (char_length(btrim(match_name)) BETWEEN 1 AND 128),
    position smallint NOT NULL CHECK (position >= 0),
    PRIMARY KEY (organization_id, workspace_id, project_id, id),
    UNIQUE (organization_id, workspace_id, project_id, logical_name) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY (organization_id, workspace_id, project_id)
        REFERENCES workspace_projects (organization_id, workspace_id, id) ON DELETE CASCADE
);

INSERT INTO workspace_project_roots (organization_id, workspace_id, project_id, id, logical_name, match_name, position)
SELECT organization_id, workspace_id, id, id, name, name, 0 FROM workspace_projects;

UPDATE workspace_projects SET primary_root_id = id;

ALTER TABLE workspace_projects
    ALTER COLUMN primary_root_id SET NOT NULL,
    ADD CONSTRAINT workspace_projects_primary_root_fkey
        FOREIGN KEY (organization_id, workspace_id, id, primary_root_id)
        REFERENCES workspace_project_roots (organization_id, workspace_id, project_id, id)
        DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE workspace_project_machines ADD COLUMN root_id uuid;
UPDATE workspace_project_machines mapping SET root_id = project.primary_root_id
FROM workspace_projects project
WHERE (mapping.organization_id, mapping.workspace_id, mapping.project_id)
    = (project.organization_id, project.workspace_id, project.id);

ALTER TABLE workspace_project_machines
    ALTER COLUMN root_id SET NOT NULL,
    DROP CONSTRAINT workspace_project_machines_pkey,
    DROP CONSTRAINT workspace_project_machines_organization_id_workspace_id_pr_fkey,
    ADD PRIMARY KEY (organization_id, workspace_id, project_id, machine_id, root_id),
    ADD UNIQUE (organization_id, workspace_id, project_id, machine_id, path),
    ADD CONSTRAINT workspace_project_machines_root_fkey
        FOREIGN KEY (organization_id, workspace_id, project_id, root_id)
        REFERENCES workspace_project_roots (organization_id, workspace_id, project_id, id) ON DELETE CASCADE;

-- Resume previously completed tombstones at the appended project cleanup steps.
UPDATE workspaces w SET cleanup_completed_at = NULL
WHERE w.status = 'deleted' AND w.cleanup_completed_at IS NOT NULL
  AND EXISTS (SELECT 1 FROM workspace_projects p
              WHERE (p.organization_id, p.workspace_id) = (w.organization_id, w.id));
