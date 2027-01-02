-- What each turn used. Without a number, the harness didn't say.
CREATE TABLE usage_turns (
    turn TEXT PRIMARY KEY,
    agent TEXT NOT NULL,
    harness TEXT NOT NULL,
    -- Where the turn is counted, in hours since 1970 and '' for no project.
    hour INTEGER NOT NULL,
    project TEXT NOT NULL,
    total INTEGER,
    input INTEGER,
    cache_read INTEGER,
    cache_written INTEGER,
    output INTEGER,
    currency TEXT,
    micros INTEGER
) STRICT, WITHOUT ROWID;

CREATE INDEX usage_turns_by_agent ON usage_turns (agent, turn);

-- Running sums, so nothing has to read every turn. The time zone of the user decides which hours are a day.
CREATE TABLE usage_hours (
    agent TEXT NOT NULL,
    project TEXT NOT NULL,
    machine TEXT NOT NULL,
    harness TEXT NOT NULL,
    hour INTEGER NOT NULL,
    turns INTEGER NOT NULL DEFAULT 0,
    -- Those with at least one report of tokens.
    turns_counted INTEGER NOT NULL DEFAULT 0,
    total INTEGER,
    input INTEGER,
    cache_read INTEGER,
    cache_written INTEGER,
    output INTEGER,
    PRIMARY KEY (agent, project, machine, harness, hour)
) STRICT, WITHOUT ROWID;

CREATE INDEX usage_hours_by_project ON usage_hours (project);
CREATE INDEX usage_hours_by_hour ON usage_hours (hour);

CREATE TABLE usage_costs (
    agent TEXT NOT NULL,
    project TEXT NOT NULL,
    machine TEXT NOT NULL,
    harness TEXT NOT NULL,
    hour INTEGER NOT NULL,
    currency TEXT NOT NULL,
    micros INTEGER NOT NULL,
    PRIMARY KEY (agent, project, machine, harness, hour, currency)
) STRICT, WITHOUT ROWID;

CREATE INDEX usage_costs_by_project ON usage_costs (project);
CREATE INDEX usage_costs_by_hour ON usage_costs (hour);

-- The last sum that a harness gave for one of its conversations.
CREATE TABLE usage_sessions (
    agent TEXT NOT NULL,
    harness TEXT NOT NULL,
    session TEXT NOT NULL,
    currency TEXT NOT NULL,
    micros INTEGER NOT NULL,
    PRIMARY KEY (agent, harness, session)
) STRICT, WITHOUT ROWID;

-- The newest limits of the account that a harness is signed in to on a machine.
CREATE TABLE usage_limits (
    machine TEXT NOT NULL,
    harness TEXT NOT NULL,
    pools TEXT NOT NULL,
    reported_at_ms INTEGER NOT NULL,
    PRIMARY KEY (machine, harness)
) STRICT, WITHOUT ROWID;
