-- For the tasks of a project that have none of their own.
CREATE TABLE tasks_project_gates (
    project TEXT PRIMARY KEY,
    gates TEXT NOT NULL
) STRICT;
