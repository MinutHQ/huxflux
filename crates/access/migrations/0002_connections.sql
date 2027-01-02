CREATE TABLE access_connections (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    -- NULL once it was removed. The rest stays, so that its work still says whose it was.
    token_hash TEXT UNIQUE,
    rights TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL
) STRICT;
