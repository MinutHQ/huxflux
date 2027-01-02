-- Whether the hub was told that the agent's browser is open.
ALTER TABLE runner_workspaces ADD COLUMN browser INTEGER NOT NULL DEFAULT 0;
