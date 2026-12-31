-- For a machine that the hub made elsewhere: its runner gets its token with this once.
ALTER TABLE machines ADD COLUMN own_code TEXT;
ALTER TABLE machines ADD COLUMN own_code_until_ms INTEGER;
