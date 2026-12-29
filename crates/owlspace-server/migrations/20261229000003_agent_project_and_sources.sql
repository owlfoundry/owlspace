ALTER TABLE agents ADD COLUMN default_project_id uuid;
-- This receipt outlives the initial one-use claim code and its expiry cleanup.
ALTER TABLE agents ADD COLUMN initial_auto_connect_receipt jsonb;
ALTER TABLE agents ADD CONSTRAINT agents_default_project_fk
    FOREIGN KEY (organization_id, workspace_id, default_project_id)
    REFERENCES workspace_projects (organization_id, workspace_id, id)
    ON DELETE SET NULL (default_project_id);

ALTER TABLE machine_project_directories
    ADD COLUMN sources jsonb NOT NULL DEFAULT '[]'::jsonb;

-- One short-lived, path-free directory per supported preview protocol and machine.
CREATE TABLE machine_runtime_option_catalogs (
    organization_id uuid NOT NULL,
    machine_id uuid NOT NULL,
    harness text NOT NULL CHECK (harness IN ('a13n-harness-ui', 'codex')),
    credential_version bigint NOT NULL,
    request_id uuid NOT NULL,
    expires_at timestamptz NOT NULL,
    settled boolean NOT NULL DEFAULT false,
    options jsonb,
    PRIMARY KEY (organization_id, machine_id, harness),
    FOREIGN KEY (organization_id, machine_id) REFERENCES machines (organization_id, id) ON DELETE CASCADE
);
