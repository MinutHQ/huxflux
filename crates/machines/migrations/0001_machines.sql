CREATE TABLE machines (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    created_at_ms INTEGER NOT NULL,
    connected INTEGER NOT NULL DEFAULT 0,
    -- Counts connections, so that messages from a replaced one can be refused.
    connection INTEGER NOT NULL DEFAULT 0,
    last_seen_at_ms INTEGER,
    version TEXT,
    spool TEXT,
    last_event INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE TABLE machines_pairing_codes (
    code_hash TEXT PRIMARY KEY,
    expires_at_ms INTEGER NOT NULL
) STRICT;

-- Only unfinished commands. A finished one is deleted.
CREATE TABLE machines_commands (
    position INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    machine TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    data TEXT NOT NULL
) STRICT;

CREATE INDEX machines_commands_order ON machines_commands (machine, position);
