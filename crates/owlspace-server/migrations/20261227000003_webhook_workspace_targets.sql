ALTER TABLE outbound_webhooks
    ADD COLUMN target_workspace_ids uuid[],
    ADD CONSTRAINT outbound_webhooks_organization_workspace_targets CHECK (
        target_workspace_ids IS NULL OR (
            workspace_id IS NULL AND cardinality(target_workspace_ids) > 0
            AND CASE WHEN array_ndims(target_workspace_ids) = 1
                THEN array_position(target_workspace_ids, NULL::uuid) IS NULL
                ELSE false END
        )
    );
