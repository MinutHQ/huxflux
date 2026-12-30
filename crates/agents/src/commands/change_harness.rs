use std::collections::BTreeMap;

use huxflux_kernel::{AgentId, Error, Result};
use huxflux_machines::machines;
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};
use serde_json::Value;

use crate::{
    agents_choices_store::save_reason,
    agents_harness_store,
    agents_model::{AgentRecord, agent_not_found},
    agents_store,
    agents_usage_flow::continue_work,
    commands::set_settings::set_settings,
};

/// From the next turn on, which starts at once if a usage limit interrupted the last one. One that runs goes on as it is. Settings belong to a harness, so those of the other one
/// stay as they were.
pub fn change_harness(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: AgentId,
    harness: &str,
    settings: BTreeMap<String, Option<Value>>,
) -> Result<()> {
    caller.require_user()?;
    let agent = agents_store::agent(tx.connection(), id)?.ok_or_else(agent_not_found)?;
    let is_other = harness != agent.harness;
    if is_other {
        switch_harness(tx, caller, &agent, harness)?;
        save_reason(tx.connection(), id, None)?;
    }
    set_settings(tx, caller, id, settings)?;
    if is_other { continue_work(tx, id) } else { Ok(()) }
}

pub(crate) fn switch_harness(
    tx: &mut Tx<'_>,
    caller: Caller,
    agent: &AgentRecord,
    harness: &str,
) -> Result<()> {
    let machines = machines(tx.connection())?;
    let known = machines.iter().find(|machine| machine.id == agent.machine);
    // A machine that never connected hasn't said what it has.
    if known.is_some_and(|machine| {
        !machine.harnesses.is_empty()
            && !machine.harnesses.iter().any(|known| known.name == harness && known.installed)
    }) {
        let text = "This coding agent is not installed on the worker's machine.";
        return Err(Error::conflict("harness_missing", text));
    }
    agents_harness_store::switch(tx.connection(), agent.id, harness)?;
    tx.publish(NewEvent {
        topic: format!("agent:{}", agent.id),
        kind: "agent.harness_changed",
        actor: Some(caller.name()),
        data: serde_json::json!({ "harness": harness }),
    })
}
