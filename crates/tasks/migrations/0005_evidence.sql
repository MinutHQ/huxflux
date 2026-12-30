-- What the worker had made for people to look at when its work was checked.
ALTER TABLE tasks_checks ADD COLUMN artifacts TEXT NOT NULL DEFAULT '[]';
