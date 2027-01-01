-- The user has put it away. It starts nothing until it is back.
ALTER TABLE agents ADD COLUMN archived_at_ms INTEGER;
ALTER TABLE agents ADD COLUMN pinned_at_ms INTEGER;
-- 'waits' until nothing runs, then 'removes' while its machine deletes the workspace.
ALTER TABLE agents ADD COLUMN deletion TEXT;
ALTER TABLE agents ADD COLUMN discards_changes INTEGER NOT NULL DEFAULT 0;
-- Only the row is left, for tasks, artifacts and workers that name it.
ALTER TABLE agents ADD COLUMN deleted_at_ms INTEGER;
