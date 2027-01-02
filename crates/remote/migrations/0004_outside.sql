-- The hub's web address for agents outside. Without a row it was never on.
CREATE TABLE remote_outside (
    only_one INTEGER PRIMARY KEY CHECK (only_one = 1),
    is_on INTEGER NOT NULL,
    -- Who gives out the certificates, and the hub's account there with its key.
    issuer TEXT NOT NULL,
    account TEXT,
    failures INTEGER NOT NULL DEFAULT 0,
    problem TEXT,
    -- Not before then, because issuers limit how often somebody may ask.
    again_at_ms INTEGER
) STRICT;

-- Older ones stay without their key, so that the user can find those that somebody else got.
CREATE TABLE remote_certificates (
    serial TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    from_ms INTEGER NOT NULL,
    ends_at_ms INTEGER NOT NULL,
    chain TEXT,
    key TEXT
) STRICT, WITHOUT ROWID;
