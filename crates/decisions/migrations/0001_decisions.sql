CREATE TABLE decisions_connection (
    only_one INTEGER PRIMARY KEY CHECK (only_one = 1),
    decider TEXT NOT NULL,
    address TEXT,
    -- Never leaves the hub, except to the decider.
    key TEXT,
    model TEXT,
    sure_enough REAL NOT NULL,
    problem TEXT
) STRICT;
