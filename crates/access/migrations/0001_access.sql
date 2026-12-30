CREATE TABLE access_pairing_codes (
    code_hash TEXT PRIMARY KEY,
    -- What it adds: a machine or a client.
    device TEXT NOT NULL,
    expires_at_ms INTEGER NOT NULL
) STRICT;

CREATE TABLE access_clients (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    created_at_ms INTEGER NOT NULL
) STRICT;
