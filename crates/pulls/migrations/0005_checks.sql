-- The user wants to know now whether it can be read, so this doesn't wait for its turn.
ALTER TABLE pulls_repositories ADD COLUMN is_asked INTEGER NOT NULL DEFAULT 0;
