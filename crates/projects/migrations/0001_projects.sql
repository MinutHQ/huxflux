CREATE TABLE projects (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    goal TEXT NOT NULL,
    state TEXT NOT NULL,
    leader TEXT NOT NULL UNIQUE,
    -- Missing until the user has approved it.
    workers INTEGER,
    tokens INTEGER,
    preset TEXT,
    -- What the leader wants to do or change, until the user has answered.
    proposal TEXT,
    proposed_at_ms INTEGER,
    -- The limit of tokens about which the leader was warned.
    warned INTEGER,
    created_by TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL
) STRICT;

-- What the leader has to know. Kept until it has received it.
CREATE TABLE projects_news (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project TEXT NOT NULL REFERENCES projects (id),
    -- Newer news about the same thing replaces this.
    about TEXT NOT NULL,
    text TEXT NOT NULL,
    -- Whether it is worth a turn, or can wait for other news.
    wakes INTEGER NOT NULL,
    -- The message it is on its way in.
    message TEXT
) STRICT;

CREATE UNIQUE INDEX projects_news_once ON projects_news (project, about) WHERE message IS NULL;
CREATE INDEX projects_news_sent ON projects_news (message) WHERE message IS NOT NULL;

-- Work that is to be merged, in this order.
CREATE TABLE projects_merges (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project TEXT NOT NULL REFERENCES projects (id),
    -- Missing if it is the leader's own work.
    task TEXT,
    workspace TEXT NOT NULL,
    repository TEXT NOT NULL,
    revision TEXT NOT NULL,
    line TEXT NOT NULL,
    state TEXT NOT NULL,
    -- The last attempt, once it has started.
    merge TEXT UNIQUE,
    -- What the worker has to solve, or why it wasn't merged.
    problem TEXT,
    UNIQUE (project, workspace, revision, line)
) STRICT;

CREATE INDEX projects_open_merges ON projects_merges (project, id)
    WHERE state IN ('waiting', 'merging', 'returning');

-- The last event that was handled.
CREATE TABLE projects_seen (
    only INTEGER PRIMARY KEY CHECK (only = 1),
    seq INTEGER NOT NULL
) STRICT;
