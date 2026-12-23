ALTER TABLE accounts
    ADD COLUMN access_revision bigint NOT NULL DEFAULT 1 CHECK (access_revision > 0);
