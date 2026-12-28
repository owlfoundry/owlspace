ALTER TABLE agent_connect_codes
    ADD COLUMN auto_request_id uuid UNIQUE,
    ADD COLUMN expected_machine_credential_version bigint,
    ADD COLUMN approved_harness text,
    ADD CONSTRAINT agent_connect_codes_auto_shape CHECK (
        (auto_request_id IS NULL AND expected_machine_credential_version IS NULL AND approved_harness IS NULL)
        OR (auto_request_id IS NOT NULL AND expected_machine_credential_version IS NOT NULL AND approved_harness IS NOT NULL)
    ) NOT VALID;
