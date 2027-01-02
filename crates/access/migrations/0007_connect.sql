-- Systems that ask the user whether they may connect. Each row is gone minutes later.
CREATE TABLE access_connect_requests (
    id TEXT PRIMARY KEY,
    -- Of the page that waits in the browser.
    page_hash TEXT NOT NULL UNIQUE,
    -- What that page shows and the user enters in an app.
    code TEXT NOT NULL,
    client TEXT NOT NULL,
    address TEXT,
    name TEXT NOT NULL,
    picture TEXT,
    redirect TEXT NOT NULL,
    state TEXT,
    -- SHA-256 in hex, like other hashes here.
    challenge TEXT NOT NULL,
    audience TEXT NOT NULL,
    asked_at_ms INTEGER NOT NULL,
    ends_at_ms INTEGER NOT NULL,
    declined INTEGER NOT NULL DEFAULT 0,
    -- Once it was allowed.
    connection TEXT REFERENCES access_connections (id),
    -- What the other system gets a token for.
    grant_hash TEXT UNIQUE,
    used INTEGER NOT NULL DEFAULT 0
) STRICT;

-- A connection that signed in by itself. Its `token_hash` belongs to a key that nobody has.
CREATE TABLE access_sign_ins (
    connection TEXT PRIMARY KEY REFERENCES access_connections (id),
    client TEXT NOT NULL,
    audience TEXT NOT NULL,
    -- The same in all of its refresh tokens, so that an old one is noticed.
    family_hash TEXT NOT NULL UNIQUE,
    refresh_hash TEXT NOT NULL,
    refresh_ends_at_ms INTEGER NOT NULL
) STRICT;

CREATE TABLE access_tokens (
    hash TEXT PRIMARY KEY,
    connection TEXT NOT NULL REFERENCES access_sign_ins (connection) ON DELETE CASCADE,
    ends_at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX access_tokens_connection ON access_tokens (connection);
