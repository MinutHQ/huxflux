-- The coding agents of plugins that it was sent last, as JSON. Empty text if it may have forgotten them.
ALTER TABLE machines ADD COLUMN offered TEXT NOT NULL DEFAULT '[]';
