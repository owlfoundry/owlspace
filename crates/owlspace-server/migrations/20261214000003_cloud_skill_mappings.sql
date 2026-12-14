CREATE TABLE cloud_skill_mappings (
    organization_id uuid NOT NULL,
    machine_id uuid NOT NULL,
    provider_kind text NOT NULL CHECK (provider_kind IN ('a13n_service', 'anthropic_managed', 'openai_agents')),
    content_digest text NOT NULL,
    remote_id text NOT NULL,
    remote_version text NOT NULL DEFAULT '',
    remote_name text NOT NULL DEFAULT '',
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (organization_id, machine_id, provider_kind, content_digest),
    FOREIGN KEY (organization_id, machine_id) REFERENCES machines (organization_id, id) ON DELETE CASCADE
);

ALTER TABLE cloud_context_bindings ADD COLUMN native_skills_mounted boolean NOT NULL DEFAULT false;
ALTER TABLE cloud_delivery_runs ADD COLUMN a13n_skill_override jsonb;
