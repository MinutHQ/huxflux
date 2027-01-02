CREATE TABLE workspaces_merges (
    id TEXT PRIMARY KEY,
    workspace TEXT NOT NULL REFERENCES workspaces (id),
    into_line TEXT NOT NULL,
    -- Asked for at first, and what was really merged at the end.
    work TEXT,
    state TEXT NOT NULL,
    revision TEXT,
    conflicts TEXT NOT NULL,
    failure TEXT,
    -- The user or an agent.
    asked_by TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL,
    command TEXT NOT NULL UNIQUE
) STRICT;

CREATE INDEX workspaces_merges_by_workspace ON workspaces_merges (workspace, created_at_ms);
