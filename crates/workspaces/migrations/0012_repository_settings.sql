-- Where new work starts, if nothing else is asked for.
ALTER TABLE workspaces_repositories ADD COLUMN base TEXT;
-- What starts the program in a workspace. Written by the user.
ALTER TABLE workspaces_repositories ADD COLUMN run_script TEXT;
