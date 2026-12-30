-- Names of hidden files and folders that agents may publish, as a list in JSON.
ALTER TABLE artifacts_settings ADD COLUMN hidden TEXT NOT NULL DEFAULT '[]';
