-- Missing if it is never paused.
ALTER TABLE sandboxes ADD COLUMN pause_minutes INTEGER;
-- What was left of its time when it was paused.
ALTER TABLE sandboxes ADD COLUMN left_ms INTEGER;
