-- Which ones the user picked together. Those that came with the earlier version have none.
ALTER TABLE importer_chats ADD COLUMN import TEXT;
CREATE INDEX importer_chats_import ON importer_chats (import, state);
CREATE INDEX importer_chats_waiting ON importer_chats (position) WHERE state = 'waiting';
