-- More logins of a harness on a machine. The logins themselves stay on the machine, and are never in here.
CREATE TABLE machines_accounts (
    machine TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    harness TEXT NOT NULL,
    -- An ID, or 'first' for the login that was already there. That one is only in here if it was renamed.
    account TEXT NOT NULL,
    name TEXT NOT NULL,
    PRIMARY KEY (machine, harness, account)
) STRICT;

CREATE UNIQUE INDEX machines_accounts_name ON machines_accounts (machine, harness, lower(name));

-- Which one new agents get.
CREATE TABLE machines_default_accounts (
    machine TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    harness TEXT NOT NULL,
    -- The ID of a repository or a project, or '' for all others.
    place TEXT NOT NULL,
    account TEXT NOT NULL,
    PRIMARY KEY (machine, harness, place)
) STRICT;
