UPDATE organizations
SET kind = 'team', personal_owner_account_id = NULL
WHERE kind = 'personal';

DROP INDEX organizations_personal_owner_idx;

ALTER TABLE organizations
    DROP COLUMN personal_owner_account_id,
    DROP CONSTRAINT organizations_kind_check,
    ADD CONSTRAINT organizations_kind_check CHECK (kind IN ('fixed', 'team'));
