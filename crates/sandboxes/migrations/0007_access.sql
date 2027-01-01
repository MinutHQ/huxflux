ALTER TABLE sandboxes ADD COLUMN level TEXT NOT NULL DEFAULT 'limited';
-- Until now, only Docker made them on this computer.
ALTER TABLE sandboxes ADD COLUMN runs_in TEXT NOT NULL DEFAULT 'cloud_sandbox';
UPDATE sandboxes SET runs_in = 'local_sandbox' WHERE kind = 'docker';
