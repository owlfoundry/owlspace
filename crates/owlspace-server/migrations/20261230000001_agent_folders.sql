-- Keep the inventory independent of the selected folders: each Machine report replaces it.
ALTER TABLE machine_project_directories RENAME TO machine_folders;

CREATE FUNCTION owlspace_valid_workspace_folders(folders text[]) RETURNS boolean
    LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE
    RETURN cardinality(folders) = 0 OR (
        array_ndims(folders) = 1 AND array_lower(folders, 1) = 1
        AND cardinality(folders) <= 64
        AND cardinality(folders) = (
            SELECT count(DISTINCT path COLLATE "C") FROM unnest(folders) AS p(path)
            WHERE octet_length(path) BETWEEN 1 AND 2048
        )
    );

ALTER TABLE agents
    ADD COLUMN workspace_folders text[] NOT NULL DEFAULT '{}',
    ADD COLUMN folders_revision bigint NOT NULL DEFAULT 0 CHECK (folders_revision >= 0),
    ADD CONSTRAINT agents_workspace_folders_check CHECK (owlspace_valid_workspace_folders(workspace_folders)),
    DROP COLUMN default_project_id;

UPDATE agents SET desired_runtime_config = NULLIF(desired_runtime_config - 'workspace_directory_mode', '{}'::jsonb)
WHERE desired_runtime_config ? 'workspace_directory_mode';
UPDATE agents SET observed_runtime_state = observed_runtime_state #- '{effective,workspace_directory_mode}'
WHERE (observed_runtime_state->'effective') ? 'workspace_directory_mode';

ALTER TABLE workspaces DROP COLUMN default_project_id;
ALTER TABLE boards DROP COLUMN project_id;
ALTER TABLE cards DROP COLUMN project_id;
ALTER TABLE channels DROP CONSTRAINT channels_shape_check, DROP COLUMN project_id;
ALTER TABLE channels ADD CONSTRAINT channels_shape_check CHECK (
    (kind IN ('public', 'private') AND dm_user_account_id IS NULL AND dm_agent_id IS NULL
        AND human_low_account_id IS NULL AND human_high_account_id IS NULL
        AND name IS NOT NULL AND posting_policy IS NOT NULL)
    OR (kind = 'dm' AND dm_user_account_id IS NOT NULL AND dm_agent_id IS NOT NULL
        AND human_low_account_id IS NULL AND human_high_account_id IS NULL
        AND posting_policy IS NULL AND loop_guard_warning_override IS NULL AND loop_guard_hard_stop_override IS NULL
        AND NOT is_default)
    OR (kind = 'human_dm' AND human_low_account_id IS NOT NULL AND human_high_account_id IS NOT NULL
        AND human_low_account_id < human_high_account_id
        AND dm_user_account_id IS NULL AND dm_agent_id IS NULL
        AND posting_policy IS NULL AND loop_guard_warning_override IS NULL AND loop_guard_hard_stop_override IS NULL
        AND name IS NULL AND NOT is_default AND thread_epoch = 1)
);

ALTER TABLE deliveries
    DROP CONSTRAINT deliveries_check8,
    DROP CONSTRAINT deliveries_route_mode_check,
    DROP COLUMN project_id,
    DROP COLUMN route_resolution,
    ADD COLUMN offered_folders_revision bigint CHECK (offered_folders_revision >= 0);

UPDATE deliveries SET route_mode = 'local' WHERE route_mode IN ('project', 'greenfield');
UPDATE deliveries SET reason = 'folders_unavailable' WHERE reason = 'project_roots_unavailable';
ALTER TABLE deliveries ADD CONSTRAINT deliveries_route_mode_check CHECK (route_mode IN ('local', 'managed'));

-- Re-offer unclaimed attempts under the new protocol without extending admission.
-- Claimed executions retain their acknowledgement and lease for recovery.
UPDATE deliveries
SET state = 'pending', offer_epoch = NULL, receipted_at = NULL, attempt_lease_until = NULL,
    retry_at = clock_timestamp(), updated_at = clock_timestamp()
WHERE route_mode = 'local' AND state IN ('offered', 'receipted');

-- The persisted cursor indexes the next cleanup step, starting at zero. Of the old
-- final five steps, only deleting idempotency records remains (formerly step 52).
UPDATE workspaces SET cleanup_step = CASE WHEN cleanup_step >= 53 THEN 52 ELSE 51 END
WHERE cleanup_step >= 51;

DROP TABLE workspace_project_machines;
ALTER TABLE workspace_projects DROP CONSTRAINT workspace_projects_primary_root_fkey;
DROP TABLE workspace_project_roots;
DROP TABLE workspace_projects;
