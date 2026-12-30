-- What was sent along, as a JSON list of attachments.
ALTER TABLE agents_messages ADD COLUMN files TEXT NOT NULL DEFAULT '[]';

-- Files from an agent's machine that the user asked for.
CREATE TABLE agents_files (
    id TEXT PRIMARY KEY,
    agent TEXT NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    command TEXT NOT NULL UNIQUE,
    -- JSON. Both are empty until the machine answers.
    file TEXT,
    failure TEXT
) STRICT;

CREATE INDEX agents_files_of_agent ON agents_files (agent, id);
