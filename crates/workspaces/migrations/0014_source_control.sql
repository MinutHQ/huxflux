-- What the user prefers for every repository, as JSON. One row at most.
CREATE TABLE workspaces_source_control (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    settings TEXT NOT NULL
) STRICT;
