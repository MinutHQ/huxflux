-- When the user sent the work back and wants to see something new. What was made until then doesn't count again.
ALTER TABLE tasks_checks ADD COLUMN artifacts_rejected_at_ms INTEGER;
