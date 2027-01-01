-- Where the user lets an agent act as them in their Chrome. Another computer has other sign-ins, so it is asked again.
CREATE TABLE sites_allowed (
    agent TEXT NOT NULL,
    machine TEXT NOT NULL,
    site TEXT NOT NULL,
    allowed_at_ms INTEGER NOT NULL,
    PRIMARY KEY (agent, machine, site)
) STRICT, WITHOUT ROWID;
