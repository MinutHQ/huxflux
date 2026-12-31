-- The outside agent that this was started for, directly or through its agents.
ALTER TABLE agents ADD COLUMN connection TEXT;
CREATE INDEX agents_by_connection ON agents (connection) WHERE connection IS NOT NULL;

-- The outside agent that wrote it.
ALTER TABLE agents_messages ADD COLUMN connection TEXT;
