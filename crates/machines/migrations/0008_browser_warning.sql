-- The user has seen what is weaker about a browser on a Mac. It is shown once, on one device.
CREATE TABLE machines_browser_warning (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    seen_at_ms INTEGER NOT NULL
) STRICT;
