-- Addresses that hear of changes to a request. Deleted once its end was told.
CREATE TABLE connections_callbacks (
    connection TEXT NOT NULL,
    request TEXT NOT NULL REFERENCES connections_requests (id) ON DELETE CASCADE,
    id TEXT NOT NULL,
    url TEXT NOT NULL,
    -- What the receiver uses to recognize this hub, chosen by the outside agent. As JSON.
    proof TEXT NOT NULL,
    -- Goes up with each change, so that one during a call isn't lost.
    changes INTEGER NOT NULL DEFAULT 0,
    failures INTEGER NOT NULL DEFAULT 0,
    -- When to call. Empty if there is nothing to tell.
    due_at_ms INTEGER,
    PRIMARY KEY (request, id)
) STRICT, WITHOUT ROWID;

CREATE INDEX connections_callbacks_due ON connections_callbacks (due_at_ms) WHERE due_at_ms IS NOT NULL;
