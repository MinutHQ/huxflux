-- Sign-ins that the hub no longer needs, until the relay knows it too.
CREATE TABLE remote_ended (
    refresh TEXT PRIMARY KEY,
    url TEXT NOT NULL,
    since_ms INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
