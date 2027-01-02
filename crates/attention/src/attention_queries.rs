use std::collections::{BTreeMap, BTreeSet};

use huxflux_access::connection_name;
use huxflux_agents::{agent, is_active};
use huxflux_kernel::{AgentId, Result, TaskId};
use huxflux_store::last_event_ms;
use huxflux_tasks::{Filter, tasks};
use huxflux_tools::role;
use rusqlite::Connection;

use crate::{
    attention_model::{Kind, Need, in_order},
    attention_sources::{SOURCES, failed},
    attention_store,
};

/// Everything that waits for the user, the most urgent first.
pub fn needs(connection: &Connection) -> Result<Vec<Need>> {
    let mut found = Vec::new();
    for source in SOURCES {
        found.extend(source(connection)?);
    }
    let working_on = working_on(connection)?;
    let failed: BTreeSet<AgentId> = failed(connection)?.into_iter().map(|last| last.agent).collect();
    let mut needs = Vec::new();
    for mut need in found {
        let Some(worker) = need.agent else {
            needs.push(need);
            continue;
        };
        if need.task.is_none() {
            // Nothing can be done for an agent that is gone, apart from its task.
            if !is_active(connection, worker)? {
                continue;
            }
            need.title = agent(connection, worker)?.name;
            need.task = working_on.get(&worker).copied();
            need.project = need.project.or(role(connection, worker)?.1);
        } else if need.kind == Kind::Stuck && failed.contains(&worker) && is_active(connection, worker)? {
            // The failure of its worker says more. If the user dismissed that, this may not take its place.
            continue;
        }
        need.asked_by = asked_by(connection, worker)?;
        needs.push(need);
    }
    let (known, now) = (attention_store::since(connection)?, last_event_ms(connection)?);
    for need in &mut needs {
        need.since_ms = known.get(&need.key).copied().unwrap_or(now);
    }
    Ok(in_order(needs))
}

/// Remembers since when each of these waits, and forgets the rest. What comes back later has begun again.
pub(crate) fn remember(connection: &Connection, needs: &[Need]) -> Result<()> {
    let known = attention_store::since(connection)?;
    for need in needs {
        attention_store::add(connection, &need.key, need.since_ms)?;
    }
    for key in known.keys().filter(|key| !needs.iter().any(|need| need.key == **key)) {
        attention_store::remove(connection, key)?;
    }
    Ok(())
}

/// Whose work an agent does, if it is an outside agent's.
pub(crate) fn asked_by(connection: &Connection, worker: AgentId) -> Result<Option<String>> {
    agent(connection, worker)?.connection.map(|id| connection_name(connection, id)).transpose()
}

fn working_on(connection: &Connection) -> Result<BTreeMap<AgentId, TaskId>> {
    let tasks = tasks(connection, &Filter::default())?;
    Ok(tasks.into_iter().filter_map(|task| Some((task.worker?.agent, task.id))).collect())
}
