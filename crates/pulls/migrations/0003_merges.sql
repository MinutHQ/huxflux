-- The last time the user asked for a pull request to be merged from here.
CREATE TABLE pulls_merges (
    pull TEXT PRIMARY KEY REFERENCES pulls (id) ON DELETE CASCADE,
    -- JSON, with what was skipped.
    merge TEXT NOT NULL,
    -- Until then the request can still be on its way, so there may be no second one.
    busy_until_ms INTEGER NOT NULL
) STRICT;
