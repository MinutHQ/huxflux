-- Which news agents get, as JSON. One row at most.
CREATE TABLE pulls_news_choices (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    choices TEXT NOT NULL
) STRICT;

-- What came while the user had such news turned off. Turning it on again sends none of it.
CREATE TABLE pulls_not_told (
    pull TEXT NOT NULL REFERENCES pulls (id) ON DELETE CASCADE,
    agent TEXT NOT NULL,
    news TEXT NOT NULL,
    PRIMARY KEY (pull, agent, news)
) STRICT, WITHOUT ROWID;
