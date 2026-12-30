-- Work that a usage limit interrupted. It is here until it continues or the user gives it up.
CREATE TABLE agents_usage_limits (
    agent TEXT PRIMARY KEY REFERENCES agents (id) ON DELETE CASCADE,
    turn TEXT NOT NULL,
    -- Missing if the harness didn't say.
    resets_at_ms INTEGER,
    waiting INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
