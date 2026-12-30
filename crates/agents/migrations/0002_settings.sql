-- What the user chose, by the ID or category that the harness uses.
ALTER TABLE agents ADD COLUMN settings TEXT NOT NULL DEFAULT '{}';
-- What the harness last listed, with what applied then. Empty until its program has started.
ALTER TABLE agents ADD COLUMN offered_settings TEXT;
