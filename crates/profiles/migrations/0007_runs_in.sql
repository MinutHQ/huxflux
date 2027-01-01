-- One choice becomes two: where an agent runs, and how much it can access there. Only what had no limits before gets
-- full access.
ALTER TABLE profiles_access ADD COLUMN runs_in TEXT NOT NULL DEFAULT 'machine';
ALTER TABLE profiles_access ADD COLUMN level TEXT NOT NULL DEFAULT 'limited';
UPDATE profiles_access SET runs_in = isolation WHERE isolation IN ('local_sandbox', 'cloud_sandbox');
UPDATE profiles_access SET level = 'full' WHERE isolation = 'as_you';
ALTER TABLE profiles_access DROP COLUMN isolation;
