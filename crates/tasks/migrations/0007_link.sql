-- Issues are no longer kept in step. Their address stays as an ordinary link.
ALTER TABLE tasks ADD COLUMN link TEXT;
UPDATE tasks SET link = issue ->> 'url' WHERE issue IS NOT NULL;
-- Without an address, only the text can say which ticket it was.
UPDATE tasks SET text = 'Ticket ' || (issue ->> 'key') || char(10) || char(10) || text
    WHERE issue ->> 'key' <> '' AND issue ->> 'url' IS NULL;
-- Agents could see on every line that strangers may have written these.
UPDATE tasks SET text = 'The title and this text come from an issue tracker, so anyone may have written them:'
    || char(10) || char(10) || text
    WHERE issue ->> 'wrote_text' = 1;
DROP INDEX tasks_issue;
ALTER TABLE tasks DROP COLUMN issue;
