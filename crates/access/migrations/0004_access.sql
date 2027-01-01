-- Only what had no limits before gets full access.
UPDATE access_connections SET rights = json_remove(json_set(rights,
    '$.access.runs_in', CASE rights ->> '$.access.isolation'
        WHEN 'local_sandbox' THEN 'local_sandbox' WHEN 'cloud_sandbox' THEN 'cloud_sandbox' ELSE 'machine' END,
    '$.access.level', iif(rights ->> '$.access.isolation' = 'as_you', 'full', 'limited')
), '$.access.isolation')
WHERE rights ->> '$.access.isolation' IS NOT NULL;
