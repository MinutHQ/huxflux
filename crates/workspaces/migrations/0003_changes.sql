-- Whether an app shows its files, so that its machine keeps the list up to date.
ALTER TABLE workspaces ADD COLUMN shown INTEGER NOT NULL DEFAULT 0;

CREATE TABLE workspaces_changes (
    workspace TEXT NOT NULL REFERENCES workspaces (id),
    path TEXT NOT NULL,
    change TEXT NOT NULL,
    PRIMARY KEY (workspace, path)
) STRICT, WITHOUT ROWID;

CREATE TABLE workspaces_change_reads (
    workspace TEXT PRIMARY KEY REFERENCES workspaces (id),
    -- When the list was right for the last time.
    read_at_ms INTEGER,
    left_out INTEGER NOT NULL,
    failure TEXT,
    delayed TEXT
) STRICT;
