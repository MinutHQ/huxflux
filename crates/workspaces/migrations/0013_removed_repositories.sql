-- The user has taken it from the list. Archived chats still need it.
ALTER TABLE workspaces_repositories ADD COLUMN removed INTEGER NOT NULL DEFAULT 0;
