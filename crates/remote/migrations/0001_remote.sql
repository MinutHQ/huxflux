CREATE TABLE remote_relay (
    only_one INTEGER PRIMARY KEY CHECK (only_one = 1),
    url TEXT NOT NULL,
    -- Shows the relay that it is this hub. The relay is not trusted, so this opens nothing else.
    token TEXT NOT NULL
) STRICT;

-- The apps that may connect from anywhere, by the key that each one made for itself.
CREATE TABLE remote_apps (
    key TEXT PRIMARY KEY,
    client TEXT NOT NULL UNIQUE
) STRICT, WITHOUT ROWID;
