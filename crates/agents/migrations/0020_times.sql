-- Missing for what was there before.
ALTER TABLE agents ADD COLUMN created_at_ms INTEGER;
ALTER TABLE agents_entries ADD COLUMN at_ms INTEGER;
