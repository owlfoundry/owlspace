CREATE SEQUENCE ws_connection_epoch AS bigint MAXVALUE 9007199254740991;

CREATE TABLE ws_connections (
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('browser', 'machine')),
    principal_id text NOT NULL,
    machine_id uuid,
    account_id uuid,
    bff_session_id uuid,
    credential_version bigint,
    daemon_generation uuid,
    gateway_url text NOT NULL,
    connection_epoch bigint PRIMARY KEY DEFAULT nextval('ws_connection_epoch'),
    state text NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'open')),
    authority_expires_at timestamptz,
    pending_expires_at timestamptz NOT NULL DEFAULT clock_timestamp() + interval '30 seconds',
    kick_requested_at timestamptz,
    kick_retry_at timestamptz,
    kick_lease_until timestamptz,
    FOREIGN KEY (organization_id, workspace_id) REFERENCES workspaces (organization_id, id),
    FOREIGN KEY (organization_id, machine_id) REFERENCES machines (organization_id, id),
    -- Binding and session rows can disappear before the Gateway acknowledges a kick.
    CHECK (
        (kind = 'browser' AND machine_id IS NULL AND credential_version IS NULL AND daemon_generation IS NULL
            AND account_id IS NOT NULL AND bff_session_id IS NOT NULL AND authority_expires_at IS NOT NULL)
        OR (kind = 'machine' AND machine_id IS NOT NULL AND credential_version IS NOT NULL AND daemon_generation IS NOT NULL
            AND account_id IS NULL AND bff_session_id IS NULL AND authority_expires_at IS NULL)
    ),
    CHECK ((kick_requested_at IS NULL) = (kick_retry_at IS NULL)),
    CHECK (kick_lease_until IS NULL OR kick_requested_at IS NOT NULL)
);

CREATE INDEX ws_connections_browser_account ON ws_connections (account_id, organization_id, workspace_id)
    WHERE kind = 'browser' AND kick_requested_at IS NULL;
CREATE INDEX ws_connections_browser_session ON ws_connections (bff_session_id)
    WHERE kind = 'browser' AND kick_requested_at IS NULL;
CREATE INDEX ws_connections_browser_recipients ON ws_connections (organization_id, workspace_id, principal_id)
    WHERE kind = 'browser' AND state = 'open' AND kick_requested_at IS NULL;
CREATE INDEX ws_connections_machine ON ws_connections (organization_id, machine_id, workspace_id, connection_epoch DESC)
    WHERE kind = 'machine' AND kick_requested_at IS NULL;
CREATE UNIQUE INDEX ws_connections_one_live_machine ON ws_connections (organization_id, workspace_id, machine_id)
    WHERE kind = 'machine' AND state = 'open' AND kick_requested_at IS NULL;
CREATE INDEX ws_connections_due_kicks ON ws_connections (COALESCE(kick_lease_until, kick_retry_at))
    WHERE kick_requested_at IS NOT NULL;
CREATE INDEX ws_connections_expired_pending ON ws_connections (pending_expires_at)
    WHERE state = 'pending' AND kick_requested_at IS NULL;

-- A Machine with pending bindings and no routable carrier sleeps until ws_open.
ALTER TABLE machines DROP CONSTRAINT machines_check1;
ALTER TABLE machines ADD COLUMN binding_lease_until timestamptz,
    ADD CONSTRAINT machines_binding_deadline_pending CHECK (binding_retry_at IS NULL OR binding_version > acked_binding_version),
    ADD CONSTRAINT machines_binding_lease_deadline CHECK (binding_lease_until IS NULL OR binding_retry_at IS NOT NULL);
CREATE INDEX machines_binding_attempt ON machines (COALESCE(binding_lease_until, binding_retry_at))
    WHERE binding_version > acked_binding_version;

CREATE INDEX ws_connections_expired_authority ON ws_connections (authority_expires_at)
    WHERE kick_requested_at IS NULL AND authority_expires_at IS NOT NULL;
