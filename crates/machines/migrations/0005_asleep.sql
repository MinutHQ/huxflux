-- The hub stopped it, so commands wait until a new runner has come.
ALTER TABLE machines ADD COLUMN asleep INTEGER NOT NULL DEFAULT 0;
