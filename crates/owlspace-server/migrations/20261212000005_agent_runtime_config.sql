ALTER TABLE machines ADD COLUMN observed_runtime_capabilities jsonb;
ALTER TABLE agents ADD COLUMN desired_runtime_config jsonb;
ALTER TABLE agents ADD COLUMN observed_runtime_state jsonb;
