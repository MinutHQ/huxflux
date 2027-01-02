CREATE TABLE pulls (
    id TEXT PRIMARY KEY,
    host TEXT NOT NULL,
    repository TEXT NOT NULL,
    number INTEGER NOT NULL,
    -- JSON. Empty until the host was asked about a pull request that the user linked.
    summary TEXT,
    details TEXT,
    -- When the details were read.
    read_at_ms INTEGER,
    -- When its newest commit was first seen.
    commit_at_ms INTEGER NOT NULL DEFAULT 0,
    -- 1 if its details are to be read, 2 if the user waits for them.
    wanted INTEGER NOT NULL DEFAULT 0,
    problem TEXT,
    UNIQUE (host, repository, number)
) STRICT;

CREATE TABLE pulls_links (
    pull TEXT NOT NULL REFERENCES pulls (id) ON DELETE CASCADE,
    agent TEXT NOT NULL,
    -- `found`, or what the user chose: `added` or `removed`.
    state TEXT NOT NULL,
    -- What was said before this isn't news.
    since_ms INTEGER NOT NULL,
    PRIMARY KEY (pull, agent)
) STRICT;

CREATE INDEX pulls_links_agent ON pulls_links (agent);

-- What each agent was told, so that nothing is told twice.
CREATE TABLE pulls_told (
    pull TEXT NOT NULL REFERENCES pulls (id) ON DELETE CASCADE,
    agent TEXT NOT NULL,
    news TEXT NOT NULL,
    PRIMARY KEY (pull, agent, news)
) STRICT, WITHOUT ROWID;

CREATE TABLE pulls_repositories (
    host TEXT NOT NULL,
    name TEXT NOT NULL,
    -- Its name now, if the host was asked. Differs after a rename.
    current TEXT,
    parent TEXT,
    cursor TEXT,
    -- Counts what happened while a request was on its way, so that its answer doesn't end the wait too early.
    revision INTEGER NOT NULL DEFAULT 0,
    read_at_ms INTEGER NOT NULL DEFAULT 0,
    next_at_ms INTEGER,
    -- After a failure.
    wait_until_ms INTEGER NOT NULL DEFAULT 0,
    failures INTEGER NOT NULL DEFAULT 0,
    problem TEXT,
    PRIMARY KEY (host, name)
) STRICT, WITHOUT ROWID;

-- Which work was published to which repository.
CREATE TABLE pulls_sources (
    host TEXT NOT NULL,
    repository TEXT NOT NULL,
    workspace TEXT NOT NULL,
    address TEXT NOT NULL,
    PRIMARY KEY (host, repository, workspace, address)
) STRICT, WITHOUT ROWID;

CREATE TABLE pulls_accounts (
    host TEXT PRIMARY KEY,
    wait_until_ms INTEGER NOT NULL DEFAULT 0,
    failures INTEGER NOT NULL DEFAULT 0,
    problem TEXT
) STRICT, WITHOUT ROWID;

CREATE TABLE pulls_limits (
    host TEXT NOT NULL,
    name TEXT NOT NULL,
    size INTEGER NOT NULL,
    remaining INTEGER NOT NULL,
    resets_at_ms INTEGER NOT NULL,
    own INTEGER NOT NULL,
    last_at_ms INTEGER NOT NULL,
    PRIMARY KEY (host, name)
) STRICT, WITHOUT ROWID;
