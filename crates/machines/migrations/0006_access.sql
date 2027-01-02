-- What agents there can be given, as JSON. It says so again after every connect.
ALTER TABLE machines DROP COLUMN isolation;
ALTER TABLE machines ADD COLUMN access TEXT NOT NULL DEFAULT '[]';
-- Commands that still wait. Only what had no limits before gets full access.
UPDATE machines_commands SET data = json_remove(json_set(data,
    '$.limits.runs_in', CASE data ->> '$.limits.isolation'
        WHEN 'local_sandbox' THEN 'local_sandbox' WHEN 'cloud_sandbox' THEN 'cloud_sandbox' ELSE 'machine' END,
    '$.limits.level', iif(data ->> '$.limits.isolation' = 'as_you', 'full', 'limited')
), '$.limits.isolation')
WHERE data ->> '$.limits.isolation' IS NOT NULL;
