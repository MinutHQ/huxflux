CREATE TABLE plugins (
    id TEXT PRIMARY KEY,
    -- What the user approved: where it came from, the name of its folder and what it says. Missing until then.
    origin TEXT,
    copy TEXT,
    manifest TEXT,
    -- What waits for approval. It never runs.
    waiting_origin TEXT,
    waiting_copy TEXT,
    waiting_manifest TEXT,
    is_on INTEGER NOT NULL DEFAULT 0,
    -- Counts what needs a new start, such as another key.
    revision INTEGER NOT NULL DEFAULT 0,
    is_running INTEGER NOT NULL DEFAULT 0,
    leaders_only INTEGER NOT NULL DEFAULT 0,
    project TEXT,
    -- Why it doesn't run.
    problem TEXT
) STRICT;

CREATE TABLE plugins_secrets (
    plugin TEXT NOT NULL REFERENCES plugins (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    -- Given only to the plugin's own program.
    value TEXT NOT NULL,
    PRIMARY KEY (plugin, name)
) STRICT;
