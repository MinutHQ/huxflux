CREATE TABLE profiles_credentials (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    -- Hosts and how it is sent, as JSON.
    content TEXT NOT NULL,
    -- As the user gave it. Only `credential_header` reads it.
    secret TEXT NOT NULL,
    version INTEGER NOT NULL
) STRICT;
