CREATE TABLE tasks (
    -- Short enough for people and agents to use.
    number INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    project TEXT,
    title TEXT NOT NULL,
    text TEXT NOT NULL,
    repository TEXT,
    gates TEXT NOT NULL,
    stage TEXT NOT NULL,
    worker TEXT,
    blocked TEXT,
    position INTEGER NOT NULL,
    created_by TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL
) STRICT;

CREATE UNIQUE INDEX tasks_one_per_worker ON tasks (worker) WHERE stage IN ('working', 'blocked', 'checking');
CREATE INDEX tasks_unfinished ON tasks (position) WHERE stage NOT IN ('done', 'closed');

CREATE TABLE tasks_dependencies (
    task TEXT NOT NULL REFERENCES tasks (id),
    needs TEXT NOT NULL REFERENCES tasks (id),
    PRIMARY KEY (task, needs)
) STRICT, WITHOUT ROWID;

CREATE INDEX tasks_dependents ON tasks_dependencies (needs);

CREATE TABLE tasks_checks (
    task TEXT NOT NULL REFERENCES tasks (id),
    round INTEGER NOT NULL,
    workspace TEXT NOT NULL,
    machine TEXT NOT NULL,
    command TEXT NOT NULL UNIQUE,
    -- The gates as they were when it started.
    gates TEXT NOT NULL,
    state TEXT NOT NULL,
    revision TEXT,
    results TEXT NOT NULL,
    problem TEXT,
    started_at_ms INTEGER NOT NULL,
    PRIMARY KEY (task, round)
) STRICT, WITHOUT ROWID;

CREATE INDEX tasks_checked_work ON tasks_checks (workspace, revision);

CREATE TABLE tasks_comments (
    id TEXT PRIMARY KEY,
    task TEXT NOT NULL REFERENCES tasks (id),
    author TEXT NOT NULL,
    text TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL
) STRICT;

CREATE INDEX tasks_comments_of ON tasks_comments (task, id);

CREATE TABLE tasks_changes (
    id TEXT PRIMARY KEY,
    task TEXT NOT NULL REFERENCES tasks (id),
    made_by TEXT NOT NULL,
    before TEXT NOT NULL,
    after TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL
) STRICT;

CREATE INDEX tasks_changes_of ON tasks_changes (task, id);
