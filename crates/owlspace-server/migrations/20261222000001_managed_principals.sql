-- Separate Workspace-owned managed principals from bearer-backed fleet identities.
ALTER TABLE machines
    ADD COLUMN ownership_mode text NOT NULL DEFAULT 'owner_bound'
        CHECK (ownership_mode IN ('owner_bound', 'workspace_shared')),
    ADD COLUMN shared_workspace_id uuid,
    ALTER COLUMN owner_account_id DROP NOT NULL,
    ADD CONSTRAINT machines_ownership CHECK (
        (ownership_mode = 'owner_bound' AND owner_account_id IS NOT NULL AND shared_workspace_id IS NULL)
        OR (ownership_mode = 'workspace_shared' AND kind = 'managed_service'
            AND owner_account_id IS NULL AND shared_workspace_id IS NOT NULL)
    ),
    ADD UNIQUE (organization_id, id, ownership_mode);

ALTER TABLE workspace_machines
    ADD COLUMN ownership_mode text NOT NULL DEFAULT 'owner_bound'
        CHECK (ownership_mode IN ('owner_bound', 'workspace_shared')),
    ADD FOREIGN KEY (organization_id, machine_id, ownership_mode)
        REFERENCES machines (organization_id, id, ownership_mode);

-- A detached binding still owns the shared Machine; reactivation reuses that row.
CREATE UNIQUE INDEX workspace_machines_shared_machine ON workspace_machines (organization_id, machine_id)
    WHERE ownership_mode = 'workspace_shared';

ALTER TABLE machines ADD CONSTRAINT machines_shared_workspace_binding
    FOREIGN KEY (organization_id, shared_workspace_id, id)
    REFERENCES workspace_machines (organization_id, workspace_id, machine_id)
    DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE agents
    ADD COLUMN ownership_mode text NOT NULL DEFAULT 'owner_bound'
        CHECK (ownership_mode IN ('owner_bound', 'workspace_shared')),
    ADD COLUMN disabled_at timestamptz,
    ALTER COLUMN owner_account_id DROP NOT NULL,
    ADD CONSTRAINT agents_ownership CHECK (
        (ownership_mode = 'owner_bound' AND owner_account_id IS NOT NULL)
        OR (ownership_mode = 'workspace_shared' AND owner_account_id IS NULL)
    ),
    ADD CONSTRAINT agents_shared_lifecycle CHECK (
        (disabled_at IS NULL OR ownership_mode = 'workspace_shared')
        AND (ownership_mode <> 'workspace_shared' OR NOT ('work' = ANY(delivery_purposes)))
    ),
    ADD UNIQUE (organization_id, workspace_id, id, ownership_mode),
    ADD FOREIGN KEY (organization_id, machine_id, ownership_mode)
        REFERENCES machines (organization_id, id, ownership_mode);

ALTER TABLE machine_credentials
    ADD COLUMN ownership_mode text NOT NULL DEFAULT 'owner_bound' CHECK (ownership_mode = 'owner_bound'),
    ADD FOREIGN KEY (organization_id, machine_id, ownership_mode)
        REFERENCES machines (organization_id, id, ownership_mode);

ALTER TABLE agent_credentials
    ADD COLUMN ownership_mode text NOT NULL DEFAULT 'owner_bound' CHECK (ownership_mode = 'owner_bound'),
    ADD FOREIGN KEY (organization_id, workspace_id, agent_id, ownership_mode)
        REFERENCES agents (organization_id, workspace_id, id, ownership_mode);
