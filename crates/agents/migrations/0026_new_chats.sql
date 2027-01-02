-- What the user's own new chats start with.
CREATE TABLE agents_new_chats (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    defaults TEXT NOT NULL
) STRICT;
