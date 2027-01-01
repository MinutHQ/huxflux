CREATE TABLE access_links (
    id TEXT PRIMARY KEY,
    system TEXT NOT NULL,
    -- Who the hub's user is there.
    person TEXT NOT NULL,
    person_name TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL
) STRICT;

-- A bot is a connection that belongs to a link. It stays after both are gone, so that its words still say whose they are.
CREATE TABLE access_bots (
    connection TEXT PRIMARY KEY REFERENCES access_connections (id),
    link TEXT NOT NULL,
    system TEXT NOT NULL,
    -- Its ID in the other system.
    code TEXT NOT NULL,
    description TEXT NOT NULL,
    picture TEXT,
    writers TEXT NOT NULL
) STRICT;

-- An empty agent means every chat.
CREATE TABLE access_mutes (
    connection TEXT NOT NULL,
    agent TEXT NOT NULL,
    PRIMARY KEY (connection, agent)
) STRICT, WITHOUT ROWID;
