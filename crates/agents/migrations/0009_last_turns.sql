-- To find the last turn of every agent without reading all turns.
CREATE INDEX agents_turns_of ON agents_turns (agent, id);
