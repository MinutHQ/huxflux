CREATE TABLE profiles (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    -- Folders and network, as JSON.
    content TEXT NOT NULL
) STRICT;

-- `scope` is 'default', a project ID or an agent ID.
CREATE TABLE profiles_access (
    scope TEXT PRIMARY KEY,
    isolation TEXT NOT NULL,
    -- Missing for the built-in one.
    profile TEXT REFERENCES profiles (id)
) STRICT, WITHOUT ROWID;
CREATE INDEX profiles_access_profile ON profiles_access (profile);
