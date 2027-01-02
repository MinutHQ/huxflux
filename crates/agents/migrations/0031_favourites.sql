-- The models that the user wants to find first.
CREATE TABLE agents_favourites (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    models TEXT NOT NULL
) STRICT;
