-- The client that pushed it over the protocol. Until the user decides, its agents may read and change it.
ALTER TABLE artifacts ADD COLUMN pushed_by TEXT;
-- What the request with this key was about. With something else, the key is refused.
ALTER TABLE artifacts_comments ADD COLUMN key_for TEXT;
ALTER TABLE artifacts_records ADD COLUMN key_for TEXT;
