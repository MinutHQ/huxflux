-- What it does now, for lists of agents. From the last use of a tool that began.
ALTER TABLE agents_turns ADD COLUMN doing TEXT;
ALTER TABLE agents_turns ADD COLUMN doing_entry TEXT;
-- Whether clients have heard of it.
ALTER TABLE agents_turns ADD COLUMN doing_told INTEGER NOT NULL DEFAULT 1;

CREATE INDEX agents_turns_to_tell ON agents_turns (id) WHERE ended = 0 AND doing_told = 0;
