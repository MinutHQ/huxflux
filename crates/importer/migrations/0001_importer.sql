-- What was imported already. Written together with the thing itself, so nothing is ever made twice.
CREATE TABLE importer_things (
    kind TEXT NOT NULL,
    -- Its ID in the earlier version.
    earlier TEXT NOT NULL,
    id TEXT NOT NULL,
    PRIMARY KEY (kind, earlier)
) STRICT, WITHOUT ROWID;

-- The last import. One that is running goes on after a restart.
CREATE TABLE importer_run (
    one INTEGER PRIMARY KEY CHECK (one = 1),
    folder TEXT NOT NULL,
    machine TEXT NOT NULL,
    state TEXT NOT NULL,
    done INTEGER NOT NULL DEFAULT 0,
    total INTEGER NOT NULL DEFAULT 0,
    problem TEXT,
    odd TEXT NOT NULL DEFAULT '[]',
    started_at_ms INTEGER NOT NULL,
    ended_at_ms INTEGER
) STRICT;
