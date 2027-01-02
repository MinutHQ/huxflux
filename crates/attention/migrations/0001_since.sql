-- Since when something waits for the user, by its key. The list itself is worked out from what other features have.
CREATE TABLE attention_since (
    key TEXT PRIMARY KEY,
    since_ms INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
