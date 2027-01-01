//! Changes and tells how far the user has read.

use std::collections::BTreeMap;

use huxflux_kernel::{AgentId, Result};
use huxflux_policy::{Caller, waiting_requests};
use huxflux_store::{NewEvent, Tx};
use huxflux_tools::{Role, role, roles};
use rusqlite::Connection;

use crate::{
    agents_events::AgentEvent,
    agents_model::agent_not_found,
    agents_reading::{Marks, Reading},
    agents_reading_store,
};

/// How far the user has read the chat with this agent.
pub fn reading(connection: &Connection, id: AgentId) -> Result<Reading> {
    Ok(marks(connection, id)?.reading(role(connection, id)?))
}

/// The same for all agents, without a query for each.
pub fn readings(connection: &Connection) -> Result<BTreeMap<AgentId, Reading>> {
    let (roles, asked) = (roles(connection)?, asked(connection)?);
    let marks = agents_reading_store::all_marks(connection)?.into_iter();
    let reading = |(id, marks): (AgentId, Marks)| {
        let role = roles.get(&id).copied().unwrap_or((Role::Worker, None));
        (id, marks.with(asked.get(&id).copied()).reading(role))
    };
    Ok(marks.map(reading).collect())
}

/// The newest request for permission that waits, by the agent that made it.
pub(crate) fn asked(connection: &Connection) -> Result<BTreeMap<AgentId, u64>> {
    // They come in the order in which they were made, so the last one stays.
    Ok(waiting_requests(connection)?.into_iter().map(|request| (request.agent, request.seq)).collect())
}

pub(crate) fn marks(connection: &Connection, id: AgentId) -> Result<Marks> {
    let marks = agents_reading_store::marks(connection, id)?.ok_or_else(agent_not_found)?;
    Ok(marks.with(asked(connection)?.get(&id).copied()))
}

/// The user has seen everything up to this event. False if that isn't new.
pub(crate) fn read_up_to(tx: &Tx<'_>, id: AgentId, to: u64) -> Result<bool> {
    let last_entry = agents_reading_store::last_entry(tx.connection(), id)?;
    let Some(marks) = marks(tx.connection(), id)?.read(to, last_entry) else { return Ok(false) };
    agents_reading_store::save_read_to(tx.connection(), id, marks.read_to)?;
    Ok(true)
}

pub(crate) fn publish_reading(tx: &mut Tx<'_>, id: AgentId, by: Caller) -> Result<()> {
    let reading = reading(tx.connection(), id)?;
    let topic = format!("agent:{id}");
    tx.publish(NewEvent::new(topic, Some(by.name()), &AgentEvent::ReadingChanged(reading))?)
}
