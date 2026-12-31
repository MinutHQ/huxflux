-- Servers that the user connected, where artifacts can live.
CREATE TABLE exchange_servers (
    id TEXT PRIMARY KEY,
    -- As the user entered it.
    url TEXT NOT NULL,
    api TEXT NOT NULL,
    name TEXT NOT NULL,
    -- Whom this hub acts for there.
    person TEXT NOT NULL,
    person_name TEXT NOT NULL,
    features TEXT NOT NULL,
    limits TEXT NOT NULL,
    -- Encrypted, with what renews it. Empty once the user has to sign in again.
    token TEXT,
    created_at_ms INTEGER NOT NULL,
    UNIQUE (url, person)
) STRICT;

-- Which artifact of this hub is which one there.
CREATE TABLE exchange_links (
    artifact TEXT PRIMARY KEY,
    server TEXT NOT NULL REFERENCES exchange_servers (id) ON DELETE CASCADE,
    remote TEXT NOT NULL,
    -- The version there that this hub has last got or sent.
    synced TEXT NOT NULL,
    UNIQUE (server, remote)
) STRICT;

-- Versions that are on their way. A key stays the same until the answer is known.
CREATE TABLE exchange_pushes (
    key TEXT PRIMARY KEY,
    artifact TEXT NOT NULL,
    server TEXT NOT NULL REFERENCES exchange_servers (id) ON DELETE CASCADE,
    -- For a new artifact there. Otherwise it is the next version of the linked one.
    space TEXT,
    version INTEGER NOT NULL,
    -- Who wants it, if it isn't the user.
    agent TEXT,
    due_at_ms INTEGER,
    failures INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE INDEX exchange_pushes_due ON exchange_pushes (due_at_ms);
