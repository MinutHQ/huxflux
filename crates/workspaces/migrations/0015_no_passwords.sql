-- SSH never uses a password from an address, and every client could read it. So it goes, also from earlier events.
DELETE FROM events
WHERE kind IN ('repository.added', 'repository.changed')
  AND lower(json_extract(data, '$.url')) LIKE 'ssh://%@%'
  AND replace(lower(json_extract(data, '$.url')), '%3a', ':') LIKE 'ssh://%:%@%';

-- `who` is everything between `ssh://` and the last `@` before the path.
CREATE TEMP TABLE workspaces_cleaned AS
WITH parts AS (
    SELECT id, substr(url, 7, instr(substr(url, 7) || '/', '/') - 1) AS place,
        substr(url, 7 + instr(substr(url, 7) || '/', '/') - 1) AS path
    FROM workspaces_repositories WHERE lower(url) LIKE 'ssh://%@%'
), split AS (
    SELECT id, path, rtrim(rtrim(place, replace(place, '@', '')), '@') AS who,
        substr(place, length(rtrim(place, replace(place, '@', ''))) + 1) AS host
    FROM parts WHERE instr(place, '@') > 0
), colon AS (
    SELECT id, path, who, host, instr(replace(replace(who, '%3a', ':'), '%3A', ':'), ':') AS at FROM split
)
SELECT id, 'ssh://' || iif(at > 1, substr(who, 1, at - 1) || '@', '') || host || path AS url
FROM colon WHERE at > 0;

UPDATE OR IGNORE workspaces_repositories
SET url = (SELECT url FROM workspaces_cleaned c WHERE c.id = workspaces_repositories.id)
WHERE id IN (SELECT id FROM workspaces_cleaned);
-- Another one has the address without the password.
UPDATE workspaces_repositories SET url = NULL
WHERE id IN (
    SELECT c.id FROM workspaces_cleaned c JOIN workspaces_repositories r ON r.id = c.id WHERE r.url <> c.url
);
DROP TABLE workspaces_cleaned;
