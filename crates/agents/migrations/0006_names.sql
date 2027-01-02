-- Where the name came from. Until now, everyone gave it on purpose.
ALTER TABLE agents ADD COLUMN name_source TEXT NOT NULL DEFAULT 'user';

-- How the user wants agents to be named. Without a row, the defaults apply.
CREATE TABLE agents_naming (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    naming TEXT NOT NULL
) STRICT;

-- Every time that a model was asked for a name. Only the last answer counts.
CREATE TABLE agents_name_requests (
    position INTEGER PRIMARY KEY AUTOINCREMENT,
    agent TEXT NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
    command TEXT NOT NULL UNIQUE,
    tokens INTEGER NOT NULL DEFAULT 0,
    failure TEXT
) STRICT;

CREATE INDEX agents_name_requests_in_order ON agents_name_requests (agent, position);
