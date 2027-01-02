-- Who made a version by editing it here, as JSON. Empty for all others.
ALTER TABLE artifacts_versions ADD COLUMN edited_by TEXT;
-- Whether it was made from one that the agents of this hub may see.
ALTER TABLE artifacts_versions ADD COLUMN is_own INTEGER NOT NULL DEFAULT 0;
