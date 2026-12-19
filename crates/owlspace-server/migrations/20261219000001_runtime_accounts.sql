ALTER TABLE agents
    ADD COLUMN share_runtime_usage boolean NOT NULL DEFAULT true,
    ADD COLUMN desired_runtime_account uuid,
    ADD COLUMN runtime_account_generation bigint NOT NULL DEFAULT 0 CHECK (runtime_account_generation >= 0),
    ADD COLUMN observed_runtime_account uuid;

CREATE TABLE machine_runtime_observations (
    organization_id uuid NOT NULL,
    machine_id uuid NOT NULL,
    credential_version bigint NOT NULL,
    report_sequence bigint NOT NULL CHECK (report_sequence > 0),
    device_login_providers jsonb NOT NULL CHECK (jsonb_typeof(device_login_providers) = 'array'),
    enabled boolean NOT NULL,
    reported_at timestamptz NOT NULL,
    PRIMARY KEY (organization_id, machine_id),
    FOREIGN KEY (organization_id, machine_id) REFERENCES machines (organization_id, id) ON DELETE CASCADE
);

CREATE TABLE machine_runtime_accounts (
    organization_id uuid NOT NULL,
    machine_id uuid NOT NULL,
    slot_id uuid NOT NULL,
    observation jsonb NOT NULL,
    PRIMARY KEY (organization_id, machine_id, slot_id),
    FOREIGN KEY (organization_id, machine_id) REFERENCES machine_runtime_observations (organization_id, machine_id) ON DELETE CASCADE
);

-- A verified slot outlives the initiating Workspace/session and its operation record.
CREATE TABLE machine_runtime_slots (
    organization_id uuid NOT NULL,
    machine_id uuid NOT NULL,
    slot_id uuid NOT NULL,
    provider text NOT NULL CHECK (provider IN ('codex', 'kimi_code')),
    PRIMARY KEY (organization_id, machine_id, slot_id),
    FOREIGN KEY (organization_id, machine_id) REFERENCES machines (organization_id, id) ON DELETE CASCADE
);

CREATE TABLE runtime_device_logins (
    organization_id uuid NOT NULL,
    machine_id uuid NOT NULL,
    id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    -- A session may be purged before an operation's cleanup.
    session_id uuid NOT NULL,
    credential_version bigint NOT NULL,
    provider text NOT NULL CHECK (provider IN ('codex', 'kimi_code')),
    status text NOT NULL CHECK (status IN ('pending', 'running', 'publishing', 'succeeded', 'failed', 'cancelled', 'expired')),
    deadline timestamptz NOT NULL,
    browser_until timestamptz NOT NULL,
    claim_id uuid,
    claim_until timestamptz,
    verification_page jsonb CHECK (jsonb_typeof(verification_page) = 'string'),
    user_code text CHECK (char_length(user_code) BETWEEN 6 AND 16),
    PRIMARY KEY (organization_id, machine_id, id),
    FOREIGN KEY (organization_id, workspace_id, machine_id)
        REFERENCES workspace_machines (organization_id, workspace_id, machine_id) ON DELETE CASCADE,
    CHECK (status NOT IN ('running', 'publishing') OR (claim_id IS NOT NULL AND claim_until IS NOT NULL)),
    CHECK ((user_code IS NULL) = (verification_page IS NULL)),
    CHECK (user_code IS NULL OR status = 'running')
);

CREATE UNIQUE INDEX runtime_device_logins_active ON runtime_device_logins (organization_id, machine_id)
    WHERE status IN ('pending', 'running', 'publishing');
CREATE INDEX runtime_device_logins_deadline ON runtime_device_logins (deadline);
CREATE INDEX runtime_device_logins_active_expiry ON runtime_device_logins (LEAST(deadline, browser_until, claim_until))
    WHERE status IN ('pending', 'running', 'publishing');
