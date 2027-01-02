-- Entries that the user pinned, to find them again.
CREATE TABLE agents_pins (
    entry TEXT PRIMARY KEY,
    agent TEXT NOT NULL,
    at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX agents_pins_agent ON agents_pins (agent);
