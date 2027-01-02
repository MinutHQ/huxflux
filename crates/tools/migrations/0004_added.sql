-- Tools that aren't part of the hub's own code, such as those of a plugin.
CREATE TABLE tools_added (
    name TEXT PRIMARY KEY,
    -- Who answers them.
    source TEXT NOT NULL,
    description TEXT NOT NULL,
    input TEXT NOT NULL,
    -- 1 if workers don't have it.
    leaders_only INTEGER NOT NULL,
    -- Only for agents in this project. Everywhere if missing.
    project TEXT
) STRICT;
