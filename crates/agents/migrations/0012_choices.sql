-- What the user lets agents choose for others. An empty project is for everything.
CREATE TABLE agents_choices (
    project TEXT PRIMARY KEY,
    choices TEXT NOT NULL
) STRICT, WITHOUT ROWID;

-- Why a leader chose this harness, model or effort. Missing if it didn't.
ALTER TABLE agents ADD COLUMN chosen_because TEXT;
