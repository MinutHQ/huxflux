-- `scope` is 'default', a project ID or an agent ID.
CREATE TABLE policy_levels (
    scope TEXT NOT NULL,
    action TEXT NOT NULL,
    level TEXT NOT NULL,
    PRIMARY KEY (scope, action)
) STRICT, WITHOUT ROWID;

CREATE TABLE policy_grants (
    id TEXT PRIMARY KEY,
    agent TEXT NOT NULL,
    project TEXT,
    action TEXT NOT NULL,
    message TEXT NOT NULL,
    gates TEXT NOT NULL,
    once INTEGER NOT NULL,
    expires_at_ms INTEGER,
    created_at_ms INTEGER NOT NULL,
    -- Set when it was used up or taken back. Never cleared.
    ended_at_ms INTEGER,
    taken_back INTEGER NOT NULL DEFAULT 0,
    -- One message gives a permission at most once, so taking it back is final.
    UNIQUE (agent, action, message)
) STRICT;
CREATE INDEX policy_grants_active ON policy_grants (action) WHERE ended_at_ms IS NULL;

CREATE TABLE policy_requests (
    id TEXT PRIMARY KEY,
    agent TEXT NOT NULL,
    project TEXT,
    action TEXT NOT NULL,
    target TEXT NOT NULL,
    summary TEXT NOT NULL,
    state TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL
) STRICT;
-- The user is never asked the same thing twice at once.
CREATE UNIQUE INDEX policy_requests_open ON policy_requests (agent, action, target) WHERE state <> 'closed';
