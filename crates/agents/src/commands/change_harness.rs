use std::collections::BTreeMap;

use huxflux_kernel::{Account, AgentId, Error, Result};
use huxflux_machines::{AccountPlace, check_account, default_account, machines};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};
use huxflux_tools::role;
use huxflux_workspaces::workspace;
use rusqlite::Connection;
use serde_json::Value;

use crate::{
    agents_choices_store::save_reason,
    agents_events::AgentEvent,
    agents_harness_store,
    agents_model::{AgentRecord, agent_not_found},
    agents_seat::Seat,
    agents_store,
    agents_usage_flow::continue_work,
    commands::set_settings::set_settings,
};

/// From the next turn on, which starts at once if a usage limit interrupted the last one. One that runs goes on as it
/// is. Settings belong to a harness, so those of the other one stay as they were.
pub fn change_harness(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: AgentId,
    (harness, account): (&str, Option<Account>),
    settings: BTreeMap<String, Option<Value>>,
) -> Result<()> {
    caller.require_user()?;
    let agent = agents_store::agent(tx.connection(), id)?.ok_or_else(agent_not_found)?;
    let account = match account {
        Some(account) => account,
        None => account_with(tx.connection(), &agent, harness)?,
    };
    let seat = Seat { harness: harness.into(), account };
    let is_other = seat != agent.seat();
    if is_other {
        switch_harness(tx, caller, &agent, &seat)?;
        save_reason(tx.connection(), id, None)?;
    }
    set_settings(tx, caller, id, settings)?;
    if is_other { continue_work(tx, id) } else { Ok(()) }
}

/// The one that it has, if it keeps its harness.
pub(crate) fn account_with(connection: &Connection, agent: &AgentRecord, harness: &str) -> Result<Account> {
    if harness == agent.harness {
        return Ok(agent.account);
    }
    let project = role(connection, agent.id)?.1;
    let repository = workspace(connection, agent.workspace)?.and_then(|place| place.repository);
    default_account(connection, agent.machine, harness, AccountPlace { project, repository })
}

pub(crate) fn switch_harness(
    tx: &mut Tx<'_>,
    caller: Caller,
    agent: &AgentRecord,
    seat: &Seat,
) -> Result<()> {
    let machines = machines(tx.connection())?;
    let known = machines.iter().find(|machine| machine.id == agent.machine);
    // A machine that never connected hasn't said what it has.
    if known.is_some_and(|machine| {
        !machine.harnesses.is_empty()
            && !machine.harnesses.iter().any(|known| known.name == seat.harness && known.installed)
    }) {
        let text = "This coding agent is not installed on the worker's machine.";
        return Err(Error::conflict("harness_missing", text));
    }
    check_account(tx.connection(), agent.machine, &seat.harness, seat.account)?;
    agents_harness_store::switch(tx.connection(), agent.id, seat)?;
    tx.publish(NewEvent::new(
        format!("agent:{}", agent.id),
        Some(caller.name()),
        &AgentEvent::HarnessChanged { harness: seat.harness.clone(), account: seat.account },
    )?)
}
