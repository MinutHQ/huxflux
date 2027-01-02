-- Keys of other systems that artifacts are exchanged with. They open nothing else.
CREATE TABLE access_artifact_keys (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    reach TEXT NOT NULL,
    can TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL,
    last_used_at_ms INTEGER
) STRICT;
