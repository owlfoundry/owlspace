ALTER TABLE cloud_service_connections
    ADD COLUMN workspace_scope text NOT NULL DEFAULT 'selected_workspaces'
    CHECK (workspace_scope IN ('all_workspaces', 'selected_workspaces'));

CREATE TABLE agent_connect_codes (
    code_hash bytea PRIMARY KEY CHECK (octet_length(code_hash) = 32),
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    machine_id uuid NOT NULL,
    agent_id uuid NOT NULL,
    issued_by_account_id uuid NOT NULL REFERENCES accounts (id),
    expires_at timestamptz NOT NULL,
    consumed_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    FOREIGN KEY (organization_id, workspace_id, machine_id, agent_id)
        REFERENCES agents (organization_id, workspace_id, machine_id, id)
);
CREATE INDEX agent_connect_codes_agent ON agent_connect_codes (organization_id, workspace_id, machine_id, agent_id);
CREATE INDEX agent_connect_codes_expiry ON agent_connect_codes (expires_at);
