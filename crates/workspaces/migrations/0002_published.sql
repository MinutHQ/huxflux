-- Every line that work in the workspace was ever on, also in other folders that the agent made.
CREATE TABLE workspaces_lines (
    position INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace TEXT NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    line TEXT NOT NULL,
    UNIQUE (workspace, line)
) STRICT;

-- What was sent to where others see it. Never deleted, because the machine forgets it.
CREATE TABLE workspaces_published (
    position INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace TEXT NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    address TEXT NOT NULL,
    -- Empty for work without a line.
    line TEXT NOT NULL,
    revision TEXT NOT NULL,
    at_ms INTEGER NOT NULL,
    UNIQUE (workspace, address, line, revision)
) STRICT;
