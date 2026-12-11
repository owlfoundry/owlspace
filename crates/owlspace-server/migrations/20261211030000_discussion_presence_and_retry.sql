-- This additive migration can run while older Core replicas serve existing kinds.
-- Retire all older Core replicas before exposing human_dm, writers_only, or Channel/DM
-- delivery retries. Once those values or retry rows exist, do not roll back to older
-- Core binaries: they do not understand the new kinds, policies, or fixed replay ranges.

ALTER TABLE channels
    ADD COLUMN human_low_account_id uuid,
    ADD COLUMN human_high_account_id uuid,
    ADD FOREIGN KEY (organization_id, human_low_account_id)
        REFERENCES organization_members (organization_id, account_id),
    ADD FOREIGN KEY (organization_id, human_high_account_id)
        REFERENCES organization_members (organization_id, account_id),
    DROP CONSTRAINT channels_kind_check,
    DROP CONSTRAINT channels_check1,
    ADD CONSTRAINT channels_kind_check CHECK (kind IN ('public', 'private', 'dm', 'human_dm')),
    ADD CONSTRAINT channels_posting_policy_check CHECK (posting_policy IN ('all_members', 'writers_only', 'managers_only')),
    ADD CONSTRAINT channels_shape_check CHECK (
        (kind IN ('public', 'private') AND dm_user_account_id IS NULL AND dm_agent_id IS NULL
            AND human_low_account_id IS NULL AND human_high_account_id IS NULL
            AND name IS NOT NULL AND posting_policy IS NOT NULL)
        OR (kind = 'dm' AND dm_user_account_id IS NOT NULL AND dm_agent_id IS NOT NULL
            AND human_low_account_id IS NULL AND human_high_account_id IS NULL
            AND posting_policy IS NULL AND loop_guard_warning_override IS NULL AND loop_guard_hard_stop_override IS NULL
            AND NOT is_default)
        OR (kind = 'human_dm' AND human_low_account_id IS NOT NULL AND human_high_account_id IS NOT NULL
            AND human_low_account_id < human_high_account_id
            AND dm_user_account_id IS NULL AND dm_agent_id IS NULL AND project_id IS NULL
            AND posting_policy IS NULL AND loop_guard_warning_override IS NULL AND loop_guard_hard_stop_override IS NULL
            AND name IS NULL AND NOT is_default AND thread_epoch = 1)
    );

CREATE UNIQUE INDEX channels_human_dm_pair_idx ON channels
    (organization_id, workspace_id, human_low_account_id, human_high_account_id) WHERE kind = 'human_dm';

ALTER TABLE notification_preferences ADD COLUMN appear_offline boolean NOT NULL DEFAULT false;

ALTER TABLE deliveries
    ADD COLUMN retry_of_delivery_id uuid,
    ADD COLUMN replay_from_seq bigint,
    ADD COLUMN replay_to_seq bigint,
    ADD COLUMN failure_channel_seq bigint,
    ADD FOREIGN KEY (organization_id, workspace_id, retry_of_delivery_id)
        REFERENCES deliveries (organization_id, workspace_id, id),
    ADD CONSTRAINT deliveries_replay_pair_check CHECK ((replay_from_seq IS NULL) = (replay_to_seq IS NULL)),
    ADD CONSTRAINT deliveries_replay_range_check CHECK (replay_from_seq IS NULL OR (
        channel_id IS NOT NULL AND retry_of_delivery_id IS NOT NULL AND replay_from_seq >= 0 AND replay_from_seq <= replay_to_seq
    )),
    ADD CONSTRAINT deliveries_failure_channel_seq_check CHECK (failure_channel_seq IS NULL OR (
        channel_id IS NOT NULL AND state = 'failed' AND failure_channel_seq >= 0
    ));

CREATE UNIQUE INDEX deliveries_retry_parent_idx ON deliveries (organization_id, workspace_id, retry_of_delivery_id)
    WHERE retry_of_delivery_id IS NOT NULL;

DROP INDEX deliveries_source_idx;
CREATE UNIQUE INDEX deliveries_source_idx ON deliveries
    (organization_id, workspace_id, purpose, source_kind, source_id, source_revision, target_agent_id)
    NULLS NOT DISTINCT WHERE source_kind IS NOT NULL AND retry_of_delivery_id IS NULL;

DROP INDEX deliveries_unoffered_dm_idx;
CREATE UNIQUE INDEX deliveries_unoffered_dm_idx ON deliveries
    (organization_id, workspace_id, channel_id, target_agent_id, thread_epoch)
    WHERE input_kind = 'dm' AND state = 'pending' AND attempt_generation = 0 AND retry_of_delivery_id IS NULL;

CREATE INDEX deliveries_channel_activity_idx ON deliveries
    (organization_id, workspace_id, channel_id, thread_epoch, target_agent_id, reserved_at DESC, id DESC)
    WHERE channel_id IS NOT NULL;
