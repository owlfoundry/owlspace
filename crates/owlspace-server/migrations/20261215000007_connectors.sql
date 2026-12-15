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
    driver_kind text NOT NULL DEFAULT 'remote_mcp' CHECK (driver_kind = 'remote_mcp'),
    endpoint_url text NOT NULL,
    auth_kind text NOT NULL CHECK (auth_kind IN ('none', 'bearer', 'custom_headers')),
    encrypted_secret bytea,
    key_version smallint NOT NULL DEFAULT 1 CHECK (key_version >= 1),
    header_names text[] NOT NULL DEFAULT '{}',
    status text NOT NULL DEFAULT 'ready' CHECK (status IN ('ready', 'error', 'disabled')),
    last_error text,
    server_instructions text,
    configuration_revision bigint NOT NULL DEFAULT 1 CHECK (configuration_revision >= 1),
    catalog_revision bigint NOT NULL DEFAULT 0 CHECK (catalog_revision >= 0),
    catalog_refreshed_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (organization_id, id),
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id),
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
    schema_bytes integer NOT NULL CHECK (schema_bytes >= 0),
    PRIMARY KEY (organization_id, connector_id, tool_name),
    FOREIGN KEY (organization_id, connector_id) REFERENCES connectors (organization_id, id) ON DELETE CASCADE
);
