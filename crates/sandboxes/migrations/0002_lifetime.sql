-- The most minutes that it runs after the user started it. Missing if there is no end.
ALTER TABLE sandboxes ADD COLUMN minutes INTEGER;
ALTER TABLE sandboxes ADD COLUMN since_ms INTEGER;
ALTER TABLE sandboxes ADD COLUMN ends_at_ms INTEGER;
ALTER TABLE sandboxes ADD COLUMN stage TEXT NOT NULL DEFAULT 'usual';
