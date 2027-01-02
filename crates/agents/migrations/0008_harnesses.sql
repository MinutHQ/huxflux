-- One row for each harness that an agent has used. It can return to one and continue there.
CREATE TABLE agents_harnesses (
    agent TEXT NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
    harness TEXT NOT NULL,
    -- The harness's own name for the conversation.
    session TEXT,
    -- The newest entry of the transcript that this session knows.
    seen INTEGER NOT NULL DEFAULT 0,
    -- How long the session is, if the harness said so.
    tokens INTEGER,
    -- What the user chose, by the ID or category that the harness uses.
    settings TEXT NOT NULL DEFAULT '{}',
    -- What the harness last listed, with what applied then. Empty until its program has started.
    offered_settings TEXT,
    PRIMARY KEY (agent, harness)
) STRICT;

INSERT INTO agents_harnesses (agent, harness, session, seen, settings, offered_settings)
SELECT id, harness, session, (SELECT coalesce(max(position), 0) FROM agents_entries WHERE agent = agents.id),
    settings, offered_settings
FROM agents;

ALTER TABLE agents DROP COLUMN session;
ALTER TABLE agents DROP COLUMN settings;
ALTER TABLE agents DROP COLUMN offered_settings;

-- The agent's own can change while a turn runs.
ALTER TABLE agents_turns ADD COLUMN harness TEXT NOT NULL DEFAULT '';
-- It started with what the harness hadn't seen yet.
ALTER TABLE agents_turns ADD COLUMN handover INTEGER NOT NULL DEFAULT 0;
UPDATE agents_turns SET harness = (SELECT harness FROM agents WHERE id = agent) WHERE start_command IS NOT NULL;
