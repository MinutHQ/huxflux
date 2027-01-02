-- Work that was brought away because its machine was about to go.
CREATE TABLE workspaces_saved (
    id INTEGER PRIMARY KEY,
    workspace TEXT NOT NULL REFERENCES workspaces (id),
    -- JSON: the names that the machine gave the work.
    pieces TEXT NOT NULL,
    -- JSON: a branch on the code host, or a file on the hub.
    place TEXT NOT NULL,
    at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX workspaces_saved_workspace ON workspaces_saved (workspace);
