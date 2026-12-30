-- When everything was done and the leader had reported. Missing while there is work to do.
ALTER TABLE projects ADD COLUMN reached_at_ms INTEGER;
-- The user has reacted to it.
ALTER TABLE projects ADD COLUMN reached_seen INTEGER NOT NULL DEFAULT 0;
