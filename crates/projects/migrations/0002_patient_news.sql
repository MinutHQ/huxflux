-- It waits as long as the leader could do nothing with it.
ALTER TABLE projects_news ADD COLUMN can_wait INTEGER NOT NULL DEFAULT 0;
