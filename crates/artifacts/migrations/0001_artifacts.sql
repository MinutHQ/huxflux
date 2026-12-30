CREATE TABLE artifacts (
    -- Short enough for people and agents to use.
    number INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    -- Who made it first. Comments go there.
    agent TEXT NOT NULL,
    project TEXT,
    kind TEXT NOT NULL,
    title TEXT NOT NULL,
    -- The number of the newest version.
    version INTEGER NOT NULL,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
) STRICT;

CREATE INDEX artifacts_of_agent ON artifacts (agent);
CREATE INDEX artifacts_of_project ON artifacts (project);

CREATE TABLE artifacts_versions (
    artifact TEXT NOT NULL REFERENCES artifacts (id) ON DELETE CASCADE,
    number INTEGER NOT NULL,
    -- The SHA-256 of the manifest, whose bytes must never change.
    hash TEXT NOT NULL,
    manifest TEXT NOT NULL,
    size INTEGER NOT NULL,
    made_by TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL,
    PRIMARY KEY (artifact, number)
) STRICT;

CREATE INDEX artifacts_versions_by ON artifacts_versions (made_by, created_at_ms);

CREATE TABLE artifacts_comments (
    id TEXT PRIMARY KEY,
    artifact TEXT NOT NULL REFERENCES artifacts (id) ON DELETE CASCADE,
    version INTEGER NOT NULL,
    place TEXT,
    text TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL,
    -- Empty until the agent gets it.
    sent_at_ms INTEGER
) STRICT;

CREATE INDEX artifacts_comments_of ON artifacts_comments (artifact, id);

-- One row, once the user has changed something.
CREATE TABLE artifacts_settings (
    one INTEGER PRIMARY KEY CHECK (one = 1),
    max_mb INTEGER NOT NULL
) STRICT;
