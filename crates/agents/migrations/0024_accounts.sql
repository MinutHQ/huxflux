-- A harness can have several logins on a machine. All work until now was with the one that was already there.
ALTER TABLE agents ADD COLUMN account TEXT NOT NULL DEFAULT 'first';
ALTER TABLE agents_turns ADD COLUMN account TEXT NOT NULL DEFAULT 'first';

-- Each account keeps its own conversations, so each has to be told what was said with another one.
CREATE TABLE agents_sessions (
    agent TEXT NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
    harness TEXT NOT NULL,
    account TEXT NOT NULL,
    -- The harness's own name for the conversation.
    session TEXT,
    -- The next turn starts a new session, from this moment of that one.
    fork_at TEXT,
    -- The newest entry of the transcript that this session knows.
    seen INTEGER NOT NULL DEFAULT 0,
    -- How long the session is, and the most that its model can hold, if the harness said so.
    tokens INTEGER,
    size INTEGER,
    PRIMARY KEY (agent, harness, account)
) STRICT;

INSERT INTO agents_sessions (agent, harness, account, session, fork_at, seen, tokens, size)
SELECT agent, harness, 'first', session, fork_at, seen, tokens, size FROM agents_harnesses;

ALTER TABLE agents_harnesses DROP COLUMN session;
ALTER TABLE agents_harnesses DROP COLUMN fork_at;
ALTER TABLE agents_harnesses DROP COLUMN seen;
ALTER TABLE agents_harnesses DROP COLUMN tokens;
ALTER TABLE agents_harnesses DROP COLUMN size;
