-- The ways to limit agents that it reported, as JSON.
ALTER TABLE machines ADD COLUMN isolation TEXT NOT NULL DEFAULT '[]';
