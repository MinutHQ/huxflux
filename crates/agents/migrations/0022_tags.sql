-- Messages between bots and the worker since the user last wrote or work was finished.
ALTER TABLE agents ADD COLUMN talked INTEGER NOT NULL DEFAULT 0;
ALTER TABLE agents_messages ADD COLUMN tags TEXT NOT NULL DEFAULT '[]';
ALTER TABLE agents_messages ADD COLUMN to_worker INTEGER NOT NULL DEFAULT 1;
-- Waits until the user lets them go on.
ALTER TABLE agents_messages ADD COLUMN held INTEGER NOT NULL DEFAULT 0;

CREATE TABLE agents_to_bots (
    entry TEXT NOT NULL,
    bot TEXT NOT NULL,
    agent TEXT NOT NULL,
    -- The worker tagged it, and not the user.
    by_worker INTEGER NOT NULL,
    held INTEGER NOT NULL,
    done INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (entry, bot)
) STRICT;
CREATE INDEX agents_to_bots_agent ON agents_to_bots (agent);
CREATE INDEX agents_to_bots_open ON agents_to_bots (entry) WHERE done = 0;

-- Where the user was tagged.
CREATE TABLE agents_mentions (
    entry TEXT PRIMARY KEY,
    agent TEXT NOT NULL,
    text TEXT NOT NULL,
    open INTEGER NOT NULL DEFAULT 1
) STRICT;
CREATE INDEX agents_mentions_open ON agents_mentions (agent) WHERE open = 1;
