CREATE TABLE crashes (
    id TEXT PRIMARY KEY,
    -- Empty for the hub's own computer.
    machine TEXT NOT NULL,
    part TEXT NOT NULL,
    plugin TEXT NOT NULL,
    at_ms INTEGER NOT NULL,
    -- The first one of those that came soon after each other.
    series TEXT NOT NULL,
    -- As JSON. Missing once the user deleted it, so that it doesn't come back.
    report TEXT
) STRICT;

CREATE INDEX crashes_of ON crashes (machine, at_ms);
CREATE INDEX crashes_series ON crashes (series);
