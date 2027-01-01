-- What is open is a question on the work of the bot. Before, it went to a system that was linked.
ALTER TABLE agents_to_bots ADD COLUMN question TEXT;
UPDATE agents_to_bots SET done = 1;
