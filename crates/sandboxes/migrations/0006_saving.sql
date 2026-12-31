-- What happens to unfinished work, for all sandboxes. Without a row, as a new hub does it.
CREATE TABLE sandboxes_saving (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    on_delete INTEGER NOT NULL,
    on_loss INTEGER NOT NULL
) STRICT;
-- For one of them. Missing if it is as for all.
ALTER TABLE sandboxes ADD COLUMN saves_on_delete INTEGER;
ALTER TABLE sandboxes ADD COLUMN saves_on_loss INTEGER;
