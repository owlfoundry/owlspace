ALTER TABLE deliveries
    ADD COLUMN transport_refusal_count smallint NOT NULL DEFAULT 0,
    ADD COLUMN legacy_incompatible_retried boolean NOT NULL DEFAULT false,
    ADD CONSTRAINT deliveries_transport_refusal_count_range
        CHECK (transport_refusal_count BETWEEN 0 AND 5) NOT VALID;
