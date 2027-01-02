-- Now the key of another system, no longer an app of this hub.
UPDATE artifacts SET pushed_by = NULL;
-- The project that it was in, because some keys only reach one.
ALTER TABLE artifacts_deleted ADD COLUMN project TEXT;
