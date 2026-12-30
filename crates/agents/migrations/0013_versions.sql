-- A hidden turn is not in the conversation now, but in a version that the user left.
ALTER TABLE agents_turns ADD COLUMN hidden INTEGER NOT NULL DEFAULT 0;
-- The machine kept the files as they were when it started.
ALTER TABLE agents_turns ADD COLUMN saved INTEGER NOT NULL DEFAULT 0;
-- Where the harness can go on from later: the end of this turn in its own conversation, and how long that was.
ALTER TABLE agents_turns ADD COLUMN session TEXT;
ALTER TABLE agents_turns ADD COLUMN cursor TEXT;
ALTER TABLE agents_turns ADD COLUMN tokens INTEGER;
CREATE INDEX agents_turns_hidden ON agents_turns (agent, id) WHERE hidden = 1;

-- The next turn starts a new session from this moment of the old one.
ALTER TABLE agents_harnesses ADD COLUMN fork_at TEXT;

-- The conversation as it was when the user went somewhere else.
CREATE TABLE agents_versions (
    id TEXT PRIMARY KEY,
    agent TEXT NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
    -- Everything in it, as a list of IDs.
    turns TEXT NOT NULL,
    -- What only fits this version, by harness.
    sessions TEXT NOT NULL,
    -- The machine kept its files, under the version's ID.
    saved INTEGER NOT NULL,
    left_at_ms INTEGER NOT NULL
) STRICT;

CREATE INDEX agents_versions_of ON agents_versions (agent, id);

-- Waits until the machine has changed the files.
CREATE TABLE agents_moves (
    agent TEXT PRIMARY KEY REFERENCES agents (id) ON DELETE CASCADE,
    -- What the conversation as it is now will be called.
    version TEXT NOT NULL,
    target TEXT NOT NULL,
    command TEXT NOT NULL UNIQUE
) STRICT;
