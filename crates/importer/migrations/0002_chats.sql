-- Chats that the user picked from those that a harness has on a machine. Each is here at most once.
CREATE TABLE importer_chats (
    position INTEGER PRIMARY KEY,
    harness TEXT NOT NULL,
    session TEXT NOT NULL,
    machine TEXT NOT NULL,
    account TEXT NOT NULL,
    folder TEXT NOT NULL,
    title TEXT,
    changed_at_ms INTEGER,
    -- 1 if it should go on in its own folder.
    stay INTEGER NOT NULL,
    state TEXT NOT NULL,
    problem TEXT,
    -- What it is here. It can be deleted by now.
    agent TEXT,
    asked_at_ms INTEGER NOT NULL,
    UNIQUE (harness, session)
) STRICT;
