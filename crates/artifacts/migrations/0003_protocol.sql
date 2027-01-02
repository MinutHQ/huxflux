-- Who made it first, if that was an agent of this hub. Comments go there.
DROP INDEX artifacts_of_agent;
ALTER TABLE artifacts ADD COLUMN maker TEXT;
UPDATE artifacts SET maker = agent;
ALTER TABLE artifacts DROP COLUMN agent;
ALTER TABLE artifacts RENAME COLUMN maker TO agent;
CREATE INDEX artifacts_of_agent ON artifacts (agent);

-- `here`, `received` if another system pushed it to this hub, or `elsewhere` if this is a copy.
ALTER TABLE artifacts ADD COLUMN origin TEXT NOT NULL DEFAULT 'here';
-- If this hub is its home: what it allows the user's agents in other systems, and its own if it came from there.
ALTER TABLE artifacts ADD COLUMN agents TEXT NOT NULL DEFAULT '[]';
-- What another home allows agents to do with the versions that came from it. Empty if none did.
ALTER TABLE artifacts ADD COLUMN home_agents TEXT;
-- With this, the same request again returns the same artifact.
ALTER TABLE artifacts ADD COLUMN key TEXT;
-- The space and version that the request was about. With others, the key is refused.
ALTER TABLE artifacts ADD COLUMN key_for TEXT;
CREATE UNIQUE INDEX artifacts_by_key ON artifacts (key);

DROP INDEX artifacts_versions_by;
ALTER TABLE artifacts_versions ADD COLUMN maker TEXT;
UPDATE artifacts_versions SET maker = made_by;
ALTER TABLE artifacts_versions DROP COLUMN made_by;
ALTER TABLE artifacts_versions RENAME COLUMN maker TO made_by;
CREATE INDEX artifacts_versions_by ON artifacts_versions (made_by, created_at_ms);
-- Who published it, if no agent of this hub did.
ALTER TABLE artifacts_versions ADD COLUMN author TEXT;
-- Whether it is only a copy of what another home has, so that it goes when the user loses access there.
ALTER TABLE artifacts_versions ADD COLUMN copied INTEGER NOT NULL DEFAULT 0;
-- Its manifest is then empty. 1 if the user deleted it, and 2 if only a copy of another home's was dropped.
ALTER TABLE artifacts_versions ADD COLUMN deleted INTEGER NOT NULL DEFAULT 0;

-- Who wrote it, if that wasn't the user in an app of this hub.
ALTER TABLE artifacts_comments ADD COLUMN author TEXT;
ALTER TABLE artifacts_comments ADD COLUMN edited_at_ms INTEGER;
ALTER TABLE artifacts_comments ADD COLUMN resolved INTEGER NOT NULL DEFAULT 0;
ALTER TABLE artifacts_comments ADD COLUMN key TEXT;
CREATE UNIQUE INDEX artifacts_comments_by_key ON artifacts_comments (artifact, key);

ALTER TABLE artifacts_settings ADD COLUMN name TEXT NOT NULL DEFAULT '';

-- So that nobody can be followed from one artifact to the next.
CREATE TABLE artifacts_secret (
    one INTEGER PRIMARY KEY CHECK (one = 1),
    secret TEXT NOT NULL
) STRICT;
INSERT INTO artifacts_secret (one, secret) VALUES (1, lower(hex(randomblob(32))));

-- Whoever asks for one of these hears that it is gone.
CREATE TABLE artifacts_deleted (
    id TEXT PRIMARY KEY,
    key TEXT UNIQUE,
    -- Whether agents could see it.
    agents INTEGER NOT NULL,
    deleted_at_ms INTEGER NOT NULL
) STRICT;

-- What the user gave to an agent or a project, although no agent of this hub made it.
CREATE TABLE artifacts_given (
    artifact TEXT NOT NULL REFERENCES artifacts (id) ON DELETE CASCADE,
    -- The ID of an agent or a project.
    receiver TEXT NOT NULL,
    can_write INTEGER NOT NULL,
    PRIMARY KEY (artifact, receiver)
) STRICT;
CREATE INDEX artifacts_given_to ON artifacts_given (receiver);

-- What people entered in a page.
CREATE TABLE artifacts_records (
    number INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    artifact TEXT NOT NULL REFERENCES artifacts (id) ON DELETE CASCADE,
    collection TEXT NOT NULL,
    person TEXT NOT NULL,
    by_agent INTEGER NOT NULL,
    -- It was promised that only its person sees it.
    only_own INTEGER NOT NULL,
    -- Empty once it is removed. The row then stays for a while, for those who follow the changes.
    value TEXT,
    author TEXT NOT NULL,
    changed_by TEXT,
    key TEXT,
    rev INTEGER NOT NULL,
    -- The number of its last change in this artifact.
    change INTEGER NOT NULL,
    created_at_ms INTEGER NOT NULL,
    changed_at_ms INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX artifacts_records_by_key ON artifacts_records (artifact, collection, person, key);
CREATE INDEX artifacts_records_changed ON artifacts_records (artifact, collection, change);

CREATE TABLE artifacts_changes (
    artifact TEXT PRIMARY KEY REFERENCES artifacts (id) ON DELETE CASCADE,
    newest INTEGER NOT NULL,
    -- Whoever knows less has to load everything again.
    oldest INTEGER NOT NULL
) STRICT;
