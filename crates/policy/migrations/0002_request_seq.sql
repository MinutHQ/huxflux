-- The number of the event that announced it. 0 for one from before this version.
ALTER TABLE policy_requests ADD COLUMN seq INTEGER NOT NULL DEFAULT 0;
