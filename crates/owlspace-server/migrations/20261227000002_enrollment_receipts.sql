ALTER TABLE enrollments
    ADD COLUMN redeemed_machine_id uuid,
    ADD CONSTRAINT enrollments_redeemed_machine_owner
        FOREIGN KEY (organization_id, redeemed_machine_id, account_id)
        REFERENCES machines (organization_id, id, owner_account_id),
    ADD CONSTRAINT enrollments_redeemed_machine_consumed CHECK (
        redeemed_machine_id IS NULL OR (
            consumed_at IS NOT NULL
            AND (recovery_machine_id IS NULL OR recovery_machine_id = redeemed_machine_id)
        )
    );
