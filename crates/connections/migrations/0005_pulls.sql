-- What an outside agent was last told about a pull request, so that it hears of each change once.
CREATE TABLE connections_pulls (
    connection TEXT NOT NULL,
    pull TEXT NOT NULL,
    -- open, merged or closed.
    state TEXT NOT NULL,
    -- The newest commit whose checks it knows, and how they went.
    checked TEXT,
    result TEXT,
    PRIMARY KEY (connection, pull)
) STRICT, WITHOUT ROWID;
