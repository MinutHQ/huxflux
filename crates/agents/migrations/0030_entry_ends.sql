-- When a tool was done. Missing for everything else, and for what an earlier version saved.
ALTER TABLE agents_entries ADD COLUMN ended_at_ms INTEGER;
