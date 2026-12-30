-- What agents used, by the project they were in at that moment. '' is work outside any project.
CREATE TABLE agents_tokens (
    agent TEXT NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
    project TEXT NOT NULL,
    new INTEGER NOT NULL,
    cached INTEGER NOT NULL,
    PRIMARY KEY (agent, project)
) STRICT, WITHOUT ROWID;

CREATE INDEX agents_tokens_by_project ON agents_tokens (project);

CREATE TABLE agents_limits (
    project TEXT PRIMARY KEY,
    -- Missing if there is no limit.
    workers INTEGER,
    tokens INTEGER,
    paused INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
