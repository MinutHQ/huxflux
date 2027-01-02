-- From the conversation of the agent that this one is a copy of. It isn't work of its own.
ALTER TABLE agents_turns ADD COLUMN copied INTEGER NOT NULL DEFAULT 0;
