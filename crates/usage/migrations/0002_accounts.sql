-- A harness can have several logins on a machine. Everything until now was used with the one that was already there.
ALTER TABLE usage_turns ADD COLUMN account TEXT NOT NULL DEFAULT 'first';

-- SQLite can't change a key, so these are made again.
CREATE TABLE usage_hours_new (
    agent TEXT NOT NULL,
    project TEXT NOT NULL,
    machine TEXT NOT NULL,
    harness TEXT NOT NULL,
    account TEXT NOT NULL,
    hour INTEGER NOT NULL,
    turns INTEGER NOT NULL DEFAULT 0,
    -- Those with at least one report of tokens.
    turns_counted INTEGER NOT NULL DEFAULT 0,
    total INTEGER,
    input INTEGER,
    cache_read INTEGER,
    cache_written INTEGER,
    output INTEGER,
    PRIMARY KEY (agent, project, machine, harness, account, hour)
) STRICT, WITHOUT ROWID;

INSERT INTO usage_hours_new
SELECT agent, project, machine, harness, 'first', hour, turns, turns_counted, total, input, cache_read, cache_written,
    output
FROM usage_hours;
DROP TABLE usage_hours;
ALTER TABLE usage_hours_new RENAME TO usage_hours;
CREATE INDEX usage_hours_by_project ON usage_hours (project);
CREATE INDEX usage_hours_by_hour ON usage_hours (hour);

CREATE TABLE usage_costs_new (
    agent TEXT NOT NULL,
    project TEXT NOT NULL,
    machine TEXT NOT NULL,
    harness TEXT NOT NULL,
    account TEXT NOT NULL,
    hour INTEGER NOT NULL,
    currency TEXT NOT NULL,
    micros INTEGER NOT NULL,
    PRIMARY KEY (agent, project, machine, harness, account, hour, currency)
) STRICT, WITHOUT ROWID;

INSERT INTO usage_costs_new
SELECT agent, project, machine, harness, 'first', hour, currency, micros FROM usage_costs;
DROP TABLE usage_costs;
ALTER TABLE usage_costs_new RENAME TO usage_costs;
CREATE INDEX usage_costs_by_project ON usage_costs (project);
CREATE INDEX usage_costs_by_hour ON usage_costs (hour);

-- The newest limits of each account.
CREATE TABLE usage_limits_new (
    machine TEXT NOT NULL,
    harness TEXT NOT NULL,
    account TEXT NOT NULL,
    pools TEXT NOT NULL,
    reported_at_ms INTEGER NOT NULL,
    PRIMARY KEY (machine, harness, account)
) STRICT, WITHOUT ROWID;

INSERT INTO usage_limits_new SELECT machine, harness, 'first', pools, reported_at_ms FROM usage_limits;
DROP TABLE usage_limits;
ALTER TABLE usage_limits_new RENAME TO usage_limits;
