-- What agents asked the user for, never the secret itself. That is a credential.
CREATE TABLE agents_secrets (
    id TEXT PRIMARY KEY,
    agent TEXT NOT NULL,
    project TEXT,
    state TEXT NOT NULL,
    -- The agent's words, as JSON.
    wanted TEXT NOT NULL,
    -- What the user gave.
    credential TEXT,
    asked_at_ms INTEGER NOT NULL
) STRICT;

CREATE INDEX agents_secrets_agent ON agents_secrets (agent);
CREATE INDEX agents_secrets_open ON agents_secrets (state) WHERE state IN ('waiting', 'later');
