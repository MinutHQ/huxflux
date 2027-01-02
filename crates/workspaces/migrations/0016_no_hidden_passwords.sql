-- `https://me:se/cret@example.com/a` and `me%3Asecret@example.com:a` were accepted too. They never worked.
CREATE TEMP TABLE workspaces_cleaned AS
WITH known AS (
    SELECT url FROM workspaces_repositories WHERE url IS NOT NULL
    UNION
    SELECT json_extract(data, '$.url') FROM events
    WHERE kind IN ('repository.added', 'repository.changed') AND json_extract(data, '$.url') IS NOT NULL
), split AS (
    SELECT url, instr(url, '://') AS at, substr(url, instr(url, '://') + 3) AS rest FROM known
), placed AS (
    SELECT url, at, rest, substr(rest, 1, instr(rest || '/', '/') - 1) AS place FROM split WHERE at > 0
), hosts AS (
    -- Without what is before its last `@`.
    SELECT url, at, rest, substr(place, length(rtrim(place, replace(place, '@', ''))) + 1) AS host FROM placed
), short AS (
    SELECT url, substr(url, 1, instr(url, ':') - 1) AS place, substr(url, instr(url, ':')) AS path
    FROM split WHERE at = 0
)
-- A port that isn't a number is the start of a password.
SELECT url, substr(url, 1, at + 2) || substr(rest, length(rtrim(rest, replace(rest, '@', ''))) + 1) AS clean
FROM hosts
WHERE host LIKE '%:%' AND host NOT LIKE '[%' AND rest LIKE '%@%'
  AND substr(host, instr(host, ':') + 1) GLOB '*[^0-9]*'
UNION ALL
SELECT url, iif(instr(lower(place), '%3a') > 1, substr(place, 1, instr(lower(place), '%3a') - 1)
    || substr(place, length(rtrim(place, replace(place, '@', '')))) || path, NULL)
FROM short WHERE instr(lower(place), '%3a') > 0 AND place LIKE '%@%';

DELETE FROM events
WHERE kind IN ('repository.added', 'repository.changed')
  AND json_extract(data, '$.url') IN (SELECT url FROM workspaces_cleaned);

UPDATE OR IGNORE workspaces_repositories
SET url = (SELECT clean FROM workspaces_cleaned c WHERE c.url = workspaces_repositories.url)
WHERE url IN (SELECT url FROM workspaces_cleaned);
-- Another one has the address without the password.
UPDATE workspaces_repositories SET url = NULL WHERE url IN (SELECT url FROM workspaces_cleaned);
DROP TABLE workspaces_cleaned;
