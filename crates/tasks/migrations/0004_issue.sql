-- The issue in an issue tracker that the task belongs to, and how it was when the hub last saw it.
ALTER TABLE tasks ADD COLUMN issue TEXT;
CREATE INDEX tasks_issue ON tasks (json_extract(issue, '$.url')) WHERE issue IS NOT NULL;
