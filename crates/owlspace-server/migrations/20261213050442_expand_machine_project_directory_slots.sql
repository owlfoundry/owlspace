ALTER TABLE machine_project_directories
    DROP CONSTRAINT machine_project_directories_slot_check,
    ADD CONSTRAINT machine_project_directories_slot_check CHECK (slot >= 1);
