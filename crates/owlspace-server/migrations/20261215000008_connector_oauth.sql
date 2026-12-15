ALTER TABLE connectors
    DROP CONSTRAINT connectors_auth_kind_check,
    DROP CONSTRAINT connectors_status_check,
    ADD CONSTRAINT connectors_auth_kind_check CHECK (auth_kind IN ('none', 'bearer', 'custom_headers', 'oauth2')),
    ADD CONSTRAINT connectors_status_check CHECK (status IN ('ready', 'error', 'disabled', 'needs_auth')),
    ADD COLUMN preset_key text,
    ADD COLUMN token_version bigint NOT NULL DEFAULT 0 CHECK (token_version >= 0),
    ADD COLUMN refresh_deadline timestamptz;

CREATE TABLE connector_auth_flows (
    state_hash bytea PRIMARY KEY,
    organization_id uuid NOT NULL,
    connector_id uuid NOT NULL,
    bff_session_id uuid NOT NULL REFERENCES bff_sessions (id) ON DELETE CASCADE,
    configuration_revision bigint NOT NULL,
    expires_at timestamptz NOT NULL,
    encrypted_pending bytea NOT NULL,
    key_version smallint NOT NULL DEFAULT 1 CHECK (key_version >= 1),
    created_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    FOREIGN KEY (organization_id, connector_id) REFERENCES connectors (organization_id, id) ON DELETE CASCADE
);
CREATE INDEX connector_auth_flows_connector ON connector_auth_flows (organization_id, connector_id);
CREATE INDEX connector_auth_flows_expiry ON connector_auth_flows (expires_at);
