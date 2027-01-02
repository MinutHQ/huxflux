CREATE TABLE notifications_devices (
    id TEXT PRIMARY KEY,
    -- The app that added it for itself. It ends with that app. Empty for a webhook.
    client TEXT,
    name TEXT NOT NULL,
    way TEXT NOT NULL,
    address TEXT NOT NULL,
    can_take_back INTEGER NOT NULL,
    problem TEXT,
    added_at_ms INTEGER NOT NULL
) STRICT;

CREATE UNIQUE INDEX notifications_one_device_per_app ON notifications_devices (client, way)
    WHERE client IS NOT NULL;

-- What was noticed already, so that it is never announced twice.
CREATE TABLE notifications_known (key TEXT PRIMARY KEY) STRICT, WITHOUT ROWID;

CREATE TABLE notifications_messages (
    id TEXT PRIMARY KEY,
    device TEXT NOT NULL REFERENCES notifications_devices (id) ON DELETE CASCADE,
    state TEXT NOT NULL,
    due_at_ms INTEGER NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0,
    made_at_ms INTEGER NOT NULL
) STRICT;

CREATE INDEX notifications_messages_due ON notifications_messages (due_at_ms)
    WHERE state IN ('planned', 'taking_back');
CREATE INDEX notifications_messages_of ON notifications_messages (device);

-- What a message is about, as long as that waits.
CREATE TABLE notifications_about (
    message TEXT NOT NULL REFERENCES notifications_messages (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    PRIMARY KEY (message, key)
) STRICT, WITHOUT ROWID;

CREATE INDEX notifications_about_key ON notifications_about (key);

-- What the user wants to hear about. An empty kind is all kinds.
CREATE TABLE notifications_choices (
    scope TEXT NOT NULL,
    kind TEXT NOT NULL,
    wanted INTEGER NOT NULL,
    PRIMARY KEY (scope, kind)
) STRICT, WITHOUT ROWID;

CREATE TABLE notifications_quiet_hours (
    only_one INTEGER PRIMARY KEY CHECK (only_one = 1),
    hours TEXT NOT NULL
) STRICT;
