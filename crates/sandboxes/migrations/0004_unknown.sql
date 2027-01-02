-- What a service has with this hub's mark although no sandbox here belongs to it, and what became of it.
CREATE TABLE sandboxes_unknown (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    -- `deleted` once the user wanted it gone. Only then may it be deleted whenever it is there.
    fate TEXT NOT NULL,
    is_there INTEGER NOT NULL,
    is_running INTEGER NOT NULL,
    since_ms INTEGER,
    problem TEXT
) STRICT, WITHOUT ROWID;
