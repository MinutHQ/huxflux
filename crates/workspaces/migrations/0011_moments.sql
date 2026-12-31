-- How the work was when it was last saved, as long as it isn't on any machine.
CREATE TABLE workspaces_moments (
    workspace TEXT PRIMARY KEY REFERENCES workspaces (id) ON DELETE CASCADE,
    revision TEXT NOT NULL,
    files TEXT NOT NULL,
    at_ms INTEGER NOT NULL
) STRICT;
