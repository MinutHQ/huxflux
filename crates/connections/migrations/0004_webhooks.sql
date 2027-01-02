-- Subscriptions of outside agents to events, which the hub sends to an address of theirs.
CREATE TABLE connections_webhooks (
    -- Follows from who wants to hear what, and where.
    id TEXT PRIMARY KEY,
    connection TEXT NOT NULL,
    -- The event.
    name TEXT NOT NULL,
    -- Only about this one.
    request TEXT,
    -- Both encrypted. The secrets, as JSON, sign what is sent.
    url TEXT NOT NULL,
    secrets TEXT NOT NULL,
    expires_at_ms INTEGER NOT NULL,
    is_active INTEGER NOT NULL DEFAULT 1,
    last_at_ms INTEGER,
    last_error TEXT,
    failed_since_ms INTEGER
) STRICT, WITHOUT ROWID;

CREATE INDEX connections_webhooks_name ON connections_webhooks (connection, name);

-- What a receiver has not accepted yet. Saved with the event itself, so a restart loses nothing.
CREATE TABLE connections_webhook_calls (
    webhook TEXT NOT NULL REFERENCES connections_webhooks (id) ON DELETE CASCADE,
    id TEXT NOT NULL,
    -- The number of the event.
    seq INTEGER NOT NULL,
    body TEXT NOT NULL,
    added_at_ms INTEGER NOT NULL,
    failures INTEGER NOT NULL DEFAULT 0,
    due_at_ms INTEGER NOT NULL,
    PRIMARY KEY (webhook, id)
) STRICT, WITHOUT ROWID;

CREATE INDEX connections_webhook_calls_due ON connections_webhook_calls (due_at_ms);
