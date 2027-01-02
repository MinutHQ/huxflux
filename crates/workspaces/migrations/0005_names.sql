-- Set once its line has got a good name, so that it never gets another.
ALTER TABLE workspaces ADD COLUMN line_named INTEGER NOT NULL DEFAULT 0;
