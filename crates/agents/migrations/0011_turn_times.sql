-- Missing for turns from before this version.
ALTER TABLE agents_turns ADD COLUMN started_at_ms INTEGER;
ALTER TABLE agents_turns ADD COLUMN ended_at_ms INTEGER;
