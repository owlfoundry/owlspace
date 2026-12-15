CREATE SEQUENCE organization_composio_config_revisions AS bigint START WITH 1 MINVALUE 1;

CREATE TABLE organization_composio_configs (
    organization_id uuid PRIMARY KEY REFERENCES organizations (id) ON DELETE CASCADE,
    encrypted_api_key bytea NOT NULL,
    key_version smallint NOT NULL DEFAULT 1 CHECK (key_version >= 1),
    configuration_revision bigint NOT NULL DEFAULT nextval('organization_composio_config_revisions') CHECK (configuration_revision >= 1),
    updated_at timestamptz NOT NULL DEFAULT statement_timestamp()
);
ALTER SEQUENCE organization_composio_config_revisions OWNED BY organization_composio_configs.configuration_revision;

ALTER TABLE connectors
    DROP CONSTRAINT connectors_driver_kind_check,
    DROP CONSTRAINT connectors_auth_kind_check,
    ADD CONSTRAINT connectors_driver_kind_check CHECK (driver_kind IN ('remote_mcp', 'composio')),
    ADD CONSTRAINT connectors_auth_kind_check CHECK (auth_kind IN ('none', 'bearer', 'custom_headers', 'oauth2', 'composio_oauth')),
    ADD CONSTRAINT connectors_driver_auth_check CHECK (
        (driver_kind = 'remote_mcp' AND auth_kind IN ('none', 'bearer', 'custom_headers', 'oauth2')) OR
        (driver_kind = 'composio' AND auth_kind = 'composio_oauth')
    ),
    ADD COLUMN composio_toolkit_slug text,
    ADD CONSTRAINT connectors_composio_toolkit_check CHECK ((driver_kind = 'composio') = (composio_toolkit_slug IS NOT NULL));

ALTER TABLE connector_tools ADD COLUMN provider_version text;
