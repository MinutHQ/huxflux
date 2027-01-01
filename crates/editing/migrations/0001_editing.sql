-- What people edit, until nobody has needed it for a week. The artifact has the result as its versions.
CREATE TABLE editing_documents (
    artifact TEXT PRIMARY KEY,
    id TEXT NOT NULL,
    -- The version of the artifact that is in it.
    version INTEGER NOT NULL,
    -- How many versions were deleted when it began. What was deleted must not stay in here.
    deleted INTEGER NOT NULL,
    -- With everything that everyone did. Later changes are in editing_changes.
    content BLOB NOT NULL,
    next_editor INTEGER NOT NULL,
    -- The first and the last change since the last version. NULL if there was none.
    changed_since_ms INTEGER,
    changed_at_ms INTEGER,
    used_at_ms INTEGER NOT NULL
) STRICT;

CREATE TABLE editing_changes (
    number INTEGER PRIMARY KEY,
    artifact TEXT NOT NULL,
    content BLOB NOT NULL
) STRICT;
CREATE INDEX editing_changes_by_artifact ON editing_changes (artifact, number);

-- One for each window that had it open.
CREATE TABLE editing_editors (
    artifact TEXT NOT NULL,
    editor INTEGER NOT NULL,
    -- The only one that may go on as this editor.
    holder TEXT NOT NULL,
    author TEXT NOT NULL,
    -- Whether they changed something since the last version.
    took_part INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (artifact, editor)
) STRICT, WITHOUT ROWID;
