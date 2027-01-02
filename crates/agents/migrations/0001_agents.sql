CREATE TABLE agents (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    harness TEXT NOT NULL,
    machine TEXT NOT NULL,
    workspace TEXT NOT NULL UNIQUE,
    started_by TEXT REFERENCES agents (id),
    -- The harness's own name for the conversation.
    session TEXT
) STRICT;

CREATE TABLE agents_turns (
    id TEXT PRIMARY KEY,
    agent TEXT NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
    -- The message that started it.
    message TEXT NOT NULL,
    state TEXT NOT NULL,
    ended INTEGER NOT NULL DEFAULT 0,
    confirmed INTEGER NOT NULL DEFAULT 0,
    start_command TEXT UNIQUE,
    stop_command TEXT UNIQUE,
    failure_code TEXT,
    failure_message TEXT
) STRICT;

CREATE UNIQUE INDEX agents_one_turn_at_a_time ON agents_turns (agent) WHERE ended = 0;

CREATE TABLE agents_messages (
    position INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    agent TEXT NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
    author TEXT,
    text TEXT NOT NULL,
    send_key TEXT,
    state TEXT NOT NULL DEFAULT 'waiting',
    sent_at_ms INTEGER NOT NULL,
    -- The turn it is on its way to. Empty while it is in the queue.
    turn TEXT REFERENCES agents_turns (id),
    command TEXT UNIQUE,
    UNIQUE (agent, send_key)
) STRICT;

CREATE INDEX agents_messages_waiting ON agents_messages (agent, position) WHERE state = 'waiting';

CREATE TABLE agents_questions (
    id TEXT PRIMARY KEY,
    turn TEXT NOT NULL REFERENCES agents_turns (id) ON DELETE CASCADE,
    content TEXT NOT NULL,
    answer TEXT
) STRICT;

CREATE INDEX agents_questions_open ON agents_questions (turn) WHERE answer IS NULL;

CREATE TABLE agents_entries (
    position INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    agent TEXT NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
    turn TEXT NOT NULL,
    kind TEXT NOT NULL,
    -- Empty for a message, whose text is in agents_messages.
    content TEXT
) STRICT;

-- Text that arrived after its entry. Adding a row is cheap, however long the text gets.
CREATE TABLE agents_entry_text (
    position INTEGER PRIMARY KEY AUTOINCREMENT,
    entry TEXT NOT NULL REFERENCES agents_entries (id) ON DELETE CASCADE,
    text TEXT NOT NULL
) STRICT;

CREATE INDEX agents_entry_text_in_order ON agents_entry_text (entry, position);

CREATE INDEX agents_entries_in_order ON agents_entries (agent, position);
