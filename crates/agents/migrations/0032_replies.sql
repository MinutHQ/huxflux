-- What a message answers, as it was when it was sent: the entry, who said it, and the words.
ALTER TABLE agents_messages ADD COLUMN reply_to TEXT;

-- Emoji that the user and the agent put on an entry.
CREATE TABLE agents_emoji (
    position INTEGER PRIMARY KEY,
    entry TEXT NOT NULL,
    agent TEXT NOT NULL,
    by TEXT NOT NULL,
    emoji TEXT NOT NULL,
    at_ms INTEGER NOT NULL,
    -- The message with which the agent hears of it.
    told_with TEXT,
    UNIQUE (entry, by, emoji)
) STRICT;
CREATE INDEX agents_emoji_agent ON agents_emoji (agent);
