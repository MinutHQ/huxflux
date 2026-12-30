-- What the hub was told was published, as for `line`.
ALTER TABLE runner_workspaces ADD COLUMN published TEXT;

-- Folders that an agent made next to its workspace, for work on the same repository.
CREATE TABLE runner_extra_folders (
    folder TEXT PRIMARY KEY,
    workspace TEXT NOT NULL REFERENCES runner_workspaces (id) ON DELETE CASCADE
) STRICT;
