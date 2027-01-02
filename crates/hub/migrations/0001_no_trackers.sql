-- The feature that kept tasks and issues in step is gone. With the tables go the keys that they held.
DROP TABLE IF EXISTS trackers_comments;
DROP TABLE IF EXISTS trackers_links;
DROP TABLE IF EXISTS trackers_connections;
DELETE FROM migrations WHERE feature = 'trackers';
