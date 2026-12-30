CREATE TABLE runner_buffer (
    only_one INTEGER PRIMARY KEY CHECK (only_one = 1),
    id TEXT NOT NULL
) STRICT;

-- Kept until the hub has saved them. Numbers are never used again, also when the table is empty.
CREATE TABLE runner_events (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    -- The command this is the result of.
    command TEXT UNIQUE,
    data TEXT NOT NULL
) STRICT;

CREATE TABLE runner_workspaces (
    id TEXT PRIMARY KEY,
    -- The version control system that made it.
    system TEXT NOT NULL,
    folder TEXT NOT NULL,
    -- What the hub was told about its line, so that a change is reported once, also after a restart.
    line TEXT,
    -- Whether the hub wants to hear about its changed files, so that this continues after a restart.
    follows_changes INTEGER NOT NULL DEFAULT 0
) STRICT;
