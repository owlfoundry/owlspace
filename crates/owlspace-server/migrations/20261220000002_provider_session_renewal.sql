ALTER TABLE bff_sessions
    ADD COLUMN provider_renew_after timestamptz,
    ADD COLUMN provider_rotation_backoff_until timestamptz,
    ADD CHECK ((provider_renew_after IS NULL AND provider_rotation_backoff_until IS NULL)
        OR provider_session_id IS NOT NULL);
