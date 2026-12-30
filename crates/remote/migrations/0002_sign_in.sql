-- For a relay that asks who somebody is. It opens nothing but the relay.
ALTER TABLE remote_relay ADD COLUMN refresh TEXT;
ALTER TABLE remote_relay ADD COLUMN account TEXT;
-- The user has to sign in, for the first time or again.
ALTER TABLE remote_relay ADD COLUMN signed_out INTEGER NOT NULL DEFAULT 0;
