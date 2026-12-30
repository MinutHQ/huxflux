-- What makes a new workspace of a repository usable. Written by the user.
CREATE TABLE workspaces_setup_scripts (
    repository TEXT PRIMARY KEY REFERENCES workspaces_repositories (id) ON DELETE CASCADE,
    script TEXT NOT NULL,
    wait INTEGER NOT NULL
) STRICT;

-- The last time it ran in a workspace.
CREATE TABLE workspaces_setups (
    workspace TEXT PRIMARY KEY REFERENCES workspaces (id) ON DELETE CASCADE,
    command TEXT NOT NULL UNIQUE,
    terminal TEXT NOT NULL,
    state TEXT NOT NULL,
    wait INTEGER NOT NULL,
    exit INTEGER,
    output TEXT NOT NULL,
    failure TEXT
) STRICT;
