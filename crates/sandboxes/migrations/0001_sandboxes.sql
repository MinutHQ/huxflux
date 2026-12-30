CREATE TABLE sandboxes (
    id TEXT PRIMARY KEY,
    machine TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    image TEXT NOT NULL,
    -- Missing for the built-in one.
    profile TEXT,
    -- What the user wants. The service makes it so.
    is_wanted INTEGER NOT NULL,
    is_running INTEGER NOT NULL DEFAULT 0,
    problem TEXT
) STRICT;
