-- An agent without a row is a worker outside any project, whose program has no token.
CREATE TABLE tools_agents (
    agent TEXT PRIMARY KEY,
    role TEXT NOT NULL DEFAULT 'worker',
    project TEXT,
    token_hash TEXT UNIQUE
) STRICT;

-- What this version of the hub offers. Written each time it starts.
CREATE TABLE tools_offered (
    role TEXT NOT NULL,
    name TEXT NOT NULL,
    PRIMARY KEY (role, name)
) STRICT;
