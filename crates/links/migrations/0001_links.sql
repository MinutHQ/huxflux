-- How to reach the system of a link. The link itself belongs to `access`.
CREATE TABLE links_systems (
    link TEXT PRIMARY KEY,
    -- As the user entered it.
    url TEXT NOT NULL UNIQUE,
    api TEXT NOT NULL,
    -- Encrypted, with what renews it.
    token TEXT,
    -- What the system was told last: where this hub is, and which bots may work here.
    told TEXT,
    tries INTEGER NOT NULL DEFAULT 0,
    next_at_ms INTEGER NOT NULL DEFAULT 0,
    -- When the list of its bots was read.
    read_at_ms INTEGER NOT NULL
) STRICT;

CREATE TABLE links_bots (
    bot TEXT PRIMARY KEY,
    link TEXT NOT NULL REFERENCES links_systems (link) ON DELETE CASCADE,
    url TEXT NOT NULL,
    -- Encrypted, until its system has it.
    key TEXT
) STRICT;

-- A conversation at a bot for each chat. A task there is one that waits for more words.
CREATE TABLE links_talks (
    bot TEXT NOT NULL REFERENCES links_bots (bot) ON DELETE CASCADE,
    agent TEXT NOT NULL,
    context TEXT,
    task TEXT,
    PRIMARY KEY (bot, agent)
) STRICT, WITHOUT ROWID;

-- Messages that are on their way to a bot, or that it works on.
CREATE TABLE links_calls (
    entry TEXT NOT NULL,
    bot TEXT NOT NULL REFERENCES links_bots (bot) ON DELETE CASCADE,
    task TEXT,
    tries INTEGER NOT NULL,
    next_at_ms INTEGER NOT NULL,
    began_at_ms INTEGER NOT NULL,
    PRIMARY KEY (entry, bot)
) STRICT, WITHOUT ROWID;
