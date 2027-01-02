-- What else happens when chats are archived.
CREATE TABLE agents_archiving (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    settings TEXT NOT NULL
) STRICT;
-- Its work was merged during its last turn, so it is archived when that ends.
ALTER TABLE agents ADD COLUMN is_merged INTEGER NOT NULL DEFAULT 0;
