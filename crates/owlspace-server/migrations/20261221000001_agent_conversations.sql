-- A responder selection owns a revision, independent of later topic or policy edits.
-- Clearing and re-selecting the same Agent never reactivates an old delivery.
ALTER TABLE channels
    ADD COLUMN default_response_agent_id uuid,
    ADD COLUMN default_response_revision bigint,
    ADD FOREIGN KEY (organization_id, workspace_id, default_response_agent_id) REFERENCES agents,
    ADD CHECK ((default_response_agent_id IS NULL) = (default_response_revision IS NULL)),
    ADD CHECK (default_response_agent_id IS NULL OR kind IN ('public', 'private'));

ALTER TABLE channel_messages
    ADD COLUMN reply_to_message_id uuid,
    ADD COLUMN default_response_revision bigint,
    ADD FOREIGN KEY (organization_id, workspace_id, channel_id, reply_to_message_id)
        REFERENCES channel_messages (organization_id, workspace_id, channel_id, id);

-- A fresh address to a previously removed target starts a distinct intent. Keep
-- prior attempts for settlement and history, but never claim or retry them again.
ALTER TABLE deliveries ADD COLUMN source_detached boolean NOT NULL DEFAULT false;
