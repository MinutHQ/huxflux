-- The most tokens that the session can hold, if the harness said so.
ALTER TABLE agents_harnesses ADD COLUMN size INTEGER;
