-- Only files that are complete. The content is on disk, under its hash.
CREATE TABLE files (
    hash TEXT PRIMARY KEY,
    size INTEGER NOT NULL,
    -- Read from the content. Set only for images that are safe to show.
    media_type TEXT,
    -- When someone last uploaded it or said they are about to use it.
    touched_at_ms INTEGER NOT NULL
) STRICT;

-- Who may know that a file is here: "user" or a machine's ID.
CREATE TABLE files_access (
    hash TEXT NOT NULL REFERENCES files (hash) ON DELETE CASCADE,
    who TEXT NOT NULL,
    PRIMARY KEY (hash, who)
) STRICT, WITHOUT ROWID;

-- What needs a file, such as a message. No cascade, so that a file in use can't be deleted.
CREATE TABLE files_uses (
    hash TEXT NOT NULL REFERENCES files (hash),
    used_by TEXT NOT NULL,
    PRIMARY KEY (hash, used_by)
) STRICT, WITHOUT ROWID;

CREATE INDEX files_uses_by_user ON files_uses (used_by);

CREATE TABLE files_uploads (
    hash TEXT NOT NULL,
    who TEXT NOT NULL,
    size INTEGER NOT NULL,
    touched_at_ms INTEGER NOT NULL,
    PRIMARY KEY (hash, who)
) STRICT, WITHOUT ROWID;
