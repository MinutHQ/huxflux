-- What the user chose and wants, and what was found, as JSON by name.
CREATE TABLE updates_saved (
    name TEXT PRIMARY KEY,
    content TEXT NOT NULL
) STRICT, WITHOUT ROWID;
