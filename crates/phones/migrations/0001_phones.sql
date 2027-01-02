-- One row for each phone and hub. The address itself is only with the phone and its hub.
CREATE TABLE phones_addresses (
    address_hash BLOB PRIMARY KEY,
    platform TEXT NOT NULL,
    app TEXT NOT NULL,
    sandbox INTEGER NOT NULL,
    -- Encrypted with a key that is not in this file.
    token BLOB NOT NULL,
    hub_key BLOB NOT NULL,
    registered_at_ms INTEGER NOT NULL,
    -- A day and not a time, so that it doesn't say when somebody got something.
    used_on INTEGER NOT NULL,
    -- Whether the platform has accepted something for it.
    proven INTEGER NOT NULL DEFAULT 0
) STRICT, WITHOUT ROWID;
CREATE INDEX phones_addresses_used ON phones_addresses (proven, used_on);

-- Tells whether the program was started with the secret that belongs to this file.
CREATE TABLE phones_secret (
    only_one INTEGER PRIMARY KEY CHECK (only_one = 1),
    made_from_it TEXT NOT NULL
) STRICT;
