use std::collections::BTreeMap;

use huxflux_agents::{accounts_at_limit, agent, context};
use huxflux_kernel::{AgentId, ProjectId, Result, TurnId};
use huxflux_machines::machines;
use jiff::Timestamp;
use rusqlite::Connection;

use crate::{
    usage_limits::{AccountLimits, forget_past},
    usage_limits_store,
    usage_model::{AgentSum, AgentUsage, Days, HOUR_MS, Period, ProjectUsage, Sum, TurnUsage},
    usage_recent::{self, RecentUsage},
    usage_store,
};

pub fn of_agent(connection: &Connection, id: AgentId) -> Result<AgentUsage> {
    let context = context(connection, id)?;
    Ok(AgentUsage { sum: usage_store::of_agent(connection, id)?, context })
}

/// The newest first, and only those before the turn `before`.
pub fn of_turns(
    connection: &Connection,
    id: AgentId,
    before: Option<TurnId>,
    most: u32,
) -> Result<Vec<TurnUsage>> {
    agent(connection, id)?;
    usage_store::turns(connection, id, before, most)
}

pub fn of_project(connection: &Connection, project: ProjectId) -> Result<ProjectUsage> {
    let mut all = Sum::default();
    let mut agents = Vec::new();
    for (agent, sum) in usage_store::of_project(connection, project)? {
        all.add(&sum);
        agents.push(AgentSum { agent, sum });
    }
    Ok(ProjectUsage { all, agents })
}

/// The last `days` in the user's time zone, today included. By default, that is UTC.
pub fn period(connection: &Connection, days: u16, zone: Option<&str>, now: Timestamp) -> Result<Period> {
    let days = Days::last(days, zone, now)?;
    Ok(days.sum(usage_store::since(connection, days.first_hour)?))
}

/// Of the last 24 hours, 7 days and 30 days.
pub fn recent_usage(connection: &Connection, now: Timestamp) -> Result<RecentUsage> {
    let hour = now.as_millisecond().div_euclid(HOUR_MS);
    let parts = |hours: i64| usage_store::parts_since(connection, hour - hours + 1);
    let [day, week, month] = usage_recent::SPANS;
    Ok(usage_recent::recent([parts(day)?, parts(week)?, parts(month)?]))
}

/// Of every account that a harness has said something about, or that holds up an agent.
pub fn usage_limits(connection: &Connection, now: Timestamp) -> Result<Vec<AccountLimits>> {
    let now_ms = now.as_millisecond();
    let mut accounts = BTreeMap::new();
    for mut account in usage_limits_store::all(connection)? {
        forget_past(&mut account.pools, now_ms);
        accounts.insert((account.machine, account.seat()), account);
    }
    for machine in machines(connection)? {
        for (seat, until_ms) in accounts_at_limit(connection, machine.id, now_ms)? {
            let account = accounts.entry((machine.id, seat.clone()));
            account.or_insert_with(|| AccountLimits::new(machine.id, seat)).hold(until_ms);
        }
    }
    Ok(accounts.into_values().collect())
}
