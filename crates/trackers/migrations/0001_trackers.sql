CREATE TABLE trackers_connections (
    id TEXT PRIMARY KEY,
    tracker TEXT NOT NULL,
    address TEXT,
    account TEXT,
    -- Never leaves the hub, except to the tracker.
    key TEXT NOT NULL,
    settings TEXT NOT NULL,
    state TEXT NOT NULL
) STRICT;

CREATE TABLE trackers_links (
    task TEXT PRIMARY KEY,
    connection TEXT NOT NULL REFERENCES trackers_connections (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    -- The tracker's own ID. Missing until the issue was read.
    issue TEXT,
    state TEXT NOT NULL
) STRICT;
-- One task for each issue.
CREATE UNIQUE INDEX trackers_links_issue ON trackers_links (connection, issue);

-- Comments that are on both sides, so that none is copied twice.
CREATE TABLE trackers_comments (
    task TEXT NOT NULL REFERENCES trackers_links (task) ON DELETE CASCADE,
    remote TEXT NOT NULL,
    PRIMARY KEY (task, remote)
) STRICT;
