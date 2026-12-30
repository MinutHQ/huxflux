-- Where the finished work of a project comes together, one line per repository.
CREATE TABLE workspaces_project_lines (
    project TEXT NOT NULL,
    repository TEXT NOT NULL REFERENCES workspaces_repositories (id),
    line TEXT NOT NULL,
    -- The machine that has it. Missing until the first merge.
    machine TEXT,
    PRIMARY KEY (project, repository)
) STRICT, WITHOUT ROWID;
