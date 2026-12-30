CREATE TABLE relay_secret (
    only_one INTEGER PRIMARY KEY CHECK (only_one = 1),
    secret BLOB NOT NULL
) STRICT;

-- People who signed in, until the device that asked for it has heard.
CREATE TABLE relay_sign_ins (
    request TEXT PRIMARY KEY,
    owner TEXT NOT NULL,
    email TEXT NOT NULL,
    vouched INTEGER NOT NULL,
    name TEXT NOT NULL,
    ends_at_ms INTEGER NOT NULL,
    -- Kept for a while, so that the same request can't be used again.
    taken INTEGER NOT NULL DEFAULT 0
) STRICT, WITHOUT ROWID;

-- Devices that stay signed in. An ID is never used again, because access tokens have it.
CREATE TABLE relay_sessions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    token_hash TEXT NOT NULL UNIQUE,
    owner TEXT NOT NULL,
    email TEXT NOT NULL,
    vouched INTEGER NOT NULL,
    name TEXT NOT NULL,
    used_at_ms INTEGER NOT NULL
) STRICT;

CREATE INDEX relay_sessions_by_owner ON relay_sessions (owner, used_at_ms);
