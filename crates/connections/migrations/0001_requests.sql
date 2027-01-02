-- One thing that an outside agent asked for. An MCP task and an A2A task are both one of these.
CREATE TABLE connections_requests (
    id TEXT PRIMARY KEY,
    connection TEXT NOT NULL,
    kind TEXT NOT NULL,
    title TEXT NOT NULL,
    -- Who works on it: the worker, or the leader of the project.
    agent TEXT NOT NULL,
    -- Its newest message to that agent, whose turn is the work. Empty for a task or project.
    message TEXT,
    task TEXT,
    project TEXT,
    state TEXT NOT NULL,
    -- The last thing that the outside agent was told, as JSON. News is what differs from it.
    told TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL,
    changed_at_ms INTEGER NOT NULL
) STRICT;

CREATE INDEX connections_requests_of ON connections_requests (connection, changed_at_ms, id);
CREATE INDEX connections_requests_open ON connections_requests (state) WHERE state IN ('working', 'input_required');

-- So that a repeated message is carried out once.
CREATE TABLE connections_keys (
    connection TEXT NOT NULL,
    key TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    request TEXT NOT NULL REFERENCES connections_requests (id) ON DELETE CASCADE,
    PRIMARY KEY (connection, key)
) STRICT, WITHOUT ROWID;

-- The newest event of the hub that was looked at.
CREATE TABLE connections_seen (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    seq INTEGER NOT NULL
) STRICT;
