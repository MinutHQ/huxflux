-- Whether nothing was left in it that would be lost, when it was last stopped.
ALTER TABLE sandboxes ADD COLUMN is_saved INTEGER NOT NULL DEFAULT 0;
-- For people: what would be lost, and why it can't be saved.
ALTER TABLE sandboxes ADD COLUMN at_risk TEXT;
