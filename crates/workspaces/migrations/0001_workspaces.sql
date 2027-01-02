CREATE TABLE workspaces_repositories (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    url TEXT UNIQUE
) STRICT;

-- Copies of a repository that are already on a machine.
CREATE TABLE workspaces_repository_folders (
    repository TEXT NOT NULL REFERENCES workspaces_repositories (id) ON DELETE CASCADE,
    machine TEXT NOT NULL,
    folder TEXT NOT NULL,
    PRIMARY KEY (repository, machine)
) STRICT;

CREATE TABLE workspaces (
    id TEXT PRIMARY KEY,
    machine TEXT NOT NULL,
    repository TEXT REFERENCES workspaces_repositories (id),
    -- What the machine last said. Before that, what was asked for.
    line TEXT,
    operation TEXT,
    base TEXT,
    -- The user's own folder, if it works directly in that.
    used_folder TEXT,
    state TEXT NOT NULL,
    -- The only command whose result still matters.
    command TEXT UNIQUE,
    folder TEXT,
    failure_code TEXT,
    failure_message TEXT
) STRICT;

CREATE UNIQUE INDEX workspaces_folder_in_use ON workspaces (machine, used_folder) WHERE state <> 'removed';

-- Not unique: this is what the machine reports, and refusing it would not change what is there.
CREATE INDEX workspaces_line_in_use ON workspaces (repository, line) WHERE state <> 'removed';
