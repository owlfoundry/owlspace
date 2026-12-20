ALTER TABLE machine_runtime_slots
    ADD COLUMN registration_order bigint GENERATED ALWAYS AS IDENTITY,
    ADD COLUMN unregistered_at timestamptz,
    DROP CONSTRAINT machine_runtime_slots_provider_check,
    ADD CHECK (provider IN ('codex', 'kimi_code', 'claude', 'kiro', 'mini_max_code', 'grok_build', 'opencode', 'qwen_code', 'qoder', 'antigravity', 'trae'));

ALTER TABLE agents
    ADD COLUMN allowed_runtime_accounts uuid[],
    ADD COLUMN runtime_account_provider text,
    ADD COLUMN runtime_account_policy_revision bigint NOT NULL DEFAULT 0
        CHECK (runtime_account_policy_revision >= 0);

UPDATE agents a
SET allowed_runtime_accounts = ARRAY[a.desired_runtime_account],
    runtime_account_provider = s.provider
FROM machine_runtime_slots s
WHERE (a.organization_id, a.machine_id, a.desired_runtime_account)
    = (s.organization_id, s.machine_id, s.slot_id);

-- An older selection that lost its registration must not become a native-default launch.
UPDATE agents
SET allowed_runtime_accounts = ARRAY[]::uuid[],
    desired_runtime_account = NULL,
    runtime_account_generation = runtime_account_generation + 1
WHERE desired_runtime_account IS NOT NULL AND allowed_runtime_accounts IS NULL;

-- Invalidate pre-policy daemon snapshots with the old selected-account projection.
UPDATE machines m
SET binding_version = m.binding_version + 1
WHERE EXISTS (SELECT 1 FROM agents a
    WHERE (a.organization_id, a.machine_id) = (m.organization_id, m.id)
        AND a.allowed_runtime_accounts IS NOT NULL);

ALTER TABLE agents
    ADD CHECK (allowed_runtime_accounts IS NULL OR cardinality(allowed_runtime_accounts) <= 32),
    ADD CHECK (desired_runtime_account IS NULL OR
        (allowed_runtime_accounts IS NOT NULL AND desired_runtime_account = ANY(allowed_runtime_accounts))),
    ADD CHECK (allowed_runtime_accounts IS NOT NULL OR runtime_account_provider IS NULL);

ALTER TABLE deliveries
    ADD COLUMN runtime_account_slot uuid,
    ADD COLUMN runtime_account_generation bigint CHECK (runtime_account_generation >= 0);
