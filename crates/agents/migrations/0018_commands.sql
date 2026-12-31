-- What a message can start with to run something of a harness. Each list is kept once, because many agents have the
-- same one.
CREATE TABLE agents_command_lists (
    hash TEXT PRIMARY KEY,
    commands TEXT NOT NULL
) STRICT;

-- The newest list of each agent. Empty until its program has listed them.
ALTER TABLE agents_harnesses ADD COLUMN commands TEXT REFERENCES agents_command_lists (hash);
ALTER TABLE agents_harnesses ADD COLUMN commands_seen_at_ms INTEGER;
CREATE INDEX agents_harnesses_commands ON agents_harnesses (commands) WHERE commands IS NOT NULL;

-- The newest list of any agent in the same place, for one that hasn't started yet.
CREATE TABLE agents_command_places (
    machine TEXT NOT NULL,
    harness TEXT NOT NULL,
    -- Empty for a folder without one.
    repository TEXT NOT NULL,
    commands TEXT NOT NULL REFERENCES agents_command_lists (hash),
    seen_at_ms INTEGER NOT NULL,
    PRIMARY KEY (machine, harness, repository)
) STRICT;

-- The user meant this message as a command. Any other is only text, whatever it starts with.
ALTER TABLE agents_messages ADD COLUMN is_command INTEGER NOT NULL DEFAULT 0;
