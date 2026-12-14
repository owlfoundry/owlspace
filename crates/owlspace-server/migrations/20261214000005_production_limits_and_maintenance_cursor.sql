ALTER TABLE workspaces
    DROP CONSTRAINT workspaces_instructions_check,
    ADD CONSTRAINT workspaces_instructions_check CHECK (char_length(instructions) <= 32000);

ALTER TABLE workspace_machines
    DROP CONSTRAINT workspace_machines_instructions_check,
    ADD CONSTRAINT workspace_machines_instructions_check CHECK (char_length(instructions) <= 32000);

ALTER TABLE agents
    DROP CONSTRAINT agents_instructions_check,
    ADD CONSTRAINT agents_instructions_check CHECK (char_length(instructions) <= 32000);

ALTER TABLE boards
    DROP CONSTRAINT boards_instructions_check,
    ADD CONSTRAINT boards_instructions_check CHECK (char_length(instructions) <= 32000);

ALTER TABLE columns
    DROP CONSTRAINT columns_instructions_check,
    ADD CONSTRAINT columns_instructions_check CHECK (char_length(instructions) <= 32000);

CREATE TABLE file_maintenance_cursor (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    organization_id uuid NOT NULL,
    workspace_id uuid NOT NULL
);

INSERT INTO file_maintenance_cursor (organization_id, workspace_id)
    VALUES ('00000000-0000-0000-0000-000000000000', '00000000-0000-0000-0000-000000000000');
