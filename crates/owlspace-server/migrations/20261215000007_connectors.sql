CREATE TABLE connectors (
    organization_id uuid NOT NULL REFERENCES organizations (id),
    workspace_id uuid,
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    scope text NOT NULL CHECK (scope IN ('organization', 'workspace', 'personal')),
    owner_account_id uuid REFERENCES accounts (id),
    slug text NOT NULL CHECK (char_length(slug) BETWEEN 1 AND 64 AND slug ~ '^[a-z0-9]+(-[a-z0-9]+)*$'),
    title text NOT NULL,
    description text NOT NULL DEFAULT '' CHECK (char_length(description) <= 512),
    enabled boolean NOT NULL DEFAULT true,
    driver_kind text NOT NULL DEFAULT 'remote_mcp' CHECK (driver_kind IN ('remote_mcp', 'composio')),
    endpoint_url text NOT NULL,
    auth_kind text NOT NULL CHECK (auth_kind IN ('none', 'bearer', 'custom_headers', 'oauth2', 'composio_oauth')),
    preset_key text,
    composio_toolkit_slug text,
    encrypted_secret bytea,
    key_version smallint NOT NULL DEFAULT 1 CHECK (key_version >= 1),
    header_names text[] NOT NULL DEFAULT '{}',
    status text NOT NULL DEFAULT 'ready' CHECK (status IN ('ready', 'error', 'disabled', 'needs_auth')),
    last_error text,
    server_instructions text,
    configuration_revision bigint NOT NULL DEFAULT 1 CHECK (configuration_revision >= 1),
    tool_count bigint NOT NULL DEFAULT 0 CHECK (tool_count >= 0),
    catalog_revision bigint NOT NULL DEFAULT 0 CHECK (catalog_revision >= 0),
    catalog_refreshed_at timestamptz,
    token_version bigint NOT NULL DEFAULT 0 CHECK (token_version >= 0),
    refresh_deadline timestamptz,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (organization_id, id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id),
    CONSTRAINT connectors_driver_auth_check CHECK (
        (driver_kind = 'remote_mcp' AND auth_kind IN ('none', 'bearer', 'custom_headers', 'oauth2')) OR
        (driver_kind = 'composio' AND auth_kind = 'composio_oauth')
    ),
    CONSTRAINT connectors_composio_toolkit_check CHECK ((driver_kind = 'composio') = (composio_toolkit_slug IS NOT NULL)),
    CONSTRAINT connectors_namespace_check CHECK (
        (scope = 'organization' AND workspace_id IS NULL AND owner_account_id IS NULL) OR
        (scope = 'workspace' AND workspace_id IS NOT NULL AND owner_account_id IS NULL) OR
        (scope = 'personal' AND workspace_id IS NULL AND owner_account_id IS NOT NULL)
    )
);
CREATE UNIQUE INDEX connectors_workspace_slugs ON connectors (organization_id, workspace_id, slug) WHERE scope = 'workspace';
CREATE UNIQUE INDEX connectors_organization_slugs ON connectors (organization_id, slug) WHERE scope = 'organization';
CREATE UNIQUE INDEX connectors_personal_slugs ON connectors (organization_id, owner_account_id, slug) WHERE scope = 'personal';

CREATE TABLE connector_tools (
    organization_id uuid NOT NULL,
    connector_id uuid NOT NULL,
    tool_name text NOT NULL,
    description text NOT NULL DEFAULT '',
    input_schema jsonb NOT NULL,
    annotations_json jsonb,
    annotation_bytes integer NOT NULL DEFAULT 0 CHECK (annotation_bytes >= 0),
    parameter_names text NOT NULL DEFAULT '',
    parameter_descriptions text NOT NULL DEFAULT '',
    provider_version text,
    schema_bytes integer NOT NULL CHECK (schema_bytes >= 0),
    PRIMARY KEY (organization_id, connector_id, tool_name),
    FOREIGN KEY (organization_id, connector_id) REFERENCES connectors (organization_id, id) ON DELETE CASCADE
);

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
CREATE INDEX connector_auth_flows_bff_session_idx ON connector_auth_flows (bff_session_id);

CREATE SEQUENCE organization_composio_config_revisions AS bigint START WITH 1 MINVALUE 1;

CREATE TABLE organization_composio_configs (
    organization_id uuid PRIMARY KEY REFERENCES organizations (id) ON DELETE CASCADE,
    encrypted_api_key bytea NOT NULL,
    key_version smallint NOT NULL DEFAULT 1 CHECK (key_version >= 1),
    configuration_revision bigint NOT NULL DEFAULT nextval('organization_composio_config_revisions') CHECK (configuration_revision >= 1),
    updated_at timestamptz NOT NULL DEFAULT statement_timestamp()
);
ALTER SEQUENCE organization_composio_config_revisions OWNED BY organization_composio_configs.configuration_revision;
