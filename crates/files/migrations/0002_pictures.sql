-- In pixels. Missing for what is no picture, and for what an earlier version saved.
ALTER TABLE files ADD COLUMN width INTEGER;
ALTER TABLE files ADD COLUMN height INTEGER;
