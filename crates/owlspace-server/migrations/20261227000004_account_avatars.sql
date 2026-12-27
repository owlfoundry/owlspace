ALTER TABLE accounts
    ADD COLUMN avatar_bytes bytea,
    ADD COLUMN avatar_mime text,
    ADD COLUMN avatar_sha256 bytea,
    ADD CONSTRAINT accounts_avatar_complete CHECK (
        (avatar_bytes IS NULL AND avatar_mime IS NULL AND avatar_sha256 IS NULL)
        OR (avatar_bytes IS NOT NULL AND avatar_mime IS NOT NULL AND avatar_sha256 IS NOT NULL
            AND octet_length(avatar_bytes) BETWEEN 1 AND 262144
            AND avatar_mime IN ('image/png', 'image/jpeg', 'image/webp')
            AND octet_length(avatar_sha256) = 32)
    );
