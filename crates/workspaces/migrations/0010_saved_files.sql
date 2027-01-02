-- Work is saved only on the hub now, so `place` is the file itself. What was pushed to a branch is still there.
DELETE FROM workspaces_saved WHERE json_extract(place, '$.file') IS NULL;
UPDATE workspaces_saved SET place = json_extract(place, '$.file');
ALTER TABLE workspaces_saved RENAME COLUMN place TO file;
-- When it is deleted.
ALTER TABLE workspaces_saved ADD COLUMN expires_at_ms INTEGER NOT NULL DEFAULT 0;
UPDATE workspaces_saved SET expires_at_ms = at_ms + 2592000000;
-- Only kept until the service confirms that it has the files. Nobody sees it until then.
ALTER TABLE workspaces_saved ADD COLUMN is_spare INTEGER NOT NULL DEFAULT 0;
