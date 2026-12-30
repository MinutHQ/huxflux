use huxflux_agents::{TurnPlace, turn_on, turn_started_by};
use huxflux_kernel::{Error, MachineId, Result, TurnId};
use huxflux_machines::Listener;
use huxflux_protocol::{
    COMMAND_DONE, HARNESS_LIMITS, HarnessLimits, RunnerEvent, TURN_COST, TURN_TOKENS, TurnCost, TurnTokens,
};
use huxflux_store::{NewEvent, Tx};
use serde_json::json;

use crate::{
    usage_limits_store,
    usage_model::{HOUR_MS, spent},
    usage_store::{self, Slot},
};

/// Counts what turns use, after `L` has handled the event. Both or neither are saved, so nothing counts twice.
pub struct UsageListener<L>(pub L);

impl<L: Listener> Listener for UsageListener<L> {
    fn received(&self, tx: &mut Tx<'_>, machine: MachineId, event: &RunnerEvent) -> Result<()> {
        self.0.received(tx, machine, event)?;
        match (event.kind.as_str(), event.command) {
            (COMMAND_DONE, Some(command)) => match turn_started_by(tx.connection(), machine, command)? {
                Some(place) => begin(tx, machine, &place).map(drop),
                None => Ok(()),
            },
            (TURN_TOKENS, _) => tokens(tx, machine, &event.content()?),
            (TURN_COST, _) => cost(tx, machine, &event.content()?),
            (HARNESS_LIMITS, _) => limits(tx, machine, &event.content()?),
            _ => Ok(()),
        }
    }
}

fn begin(tx: &Tx<'_>, machine: MachineId, place: &TurnPlace) -> Result<Slot> {
    let slot = Slot::new(place, machine, tx.now().as_millisecond().div_euclid(HOUR_MS));
    usage_store::begin(tx.connection(), place.turn, &slot)?;
    Ok(slot)
}

fn place(tx: &Tx<'_>, machine: MachineId, turn: TurnId) -> Result<TurnPlace> {
    let gone = || Error::not_found("turn_not_found", "This machine has no such turn.");
    turn_on(tx.connection(), machine, turn)?.ok_or_else(gone)
}

fn tokens(tx: &Tx<'_>, machine: MachineId, TurnTokens { turn, used }: &TurnTokens) -> Result<()> {
    let slot = begin(tx, machine, &place(tx, machine, *turn)?)?;
    usage_store::add_tokens(tx.connection(), *turn, &slot, used)
}

fn cost(tx: &mut Tx<'_>, machine: MachineId, now: &TurnCost) -> Result<()> {
    let place = place(tx, machine, now.turn)?;
    let slot = begin(tx, machine, &place)?;
    let before = usage_store::swap_session_cost(tx.connection(), &place, &now.session, &now.sum)?;
    let Some(new) = spent(before.as_ref(), &now.sum, now.from_start) else { return Ok(()) };
    usage_store::add_cost(tx.connection(), now.turn, &slot, &new)?;
    tx.publish(NewEvent {
        topic: format!("agent:{}", place.agent),
        kind: "usage.cost_added",
        actor: None,
        data: json!({ "turn": now.turn, "cost": new }),
    })
}

fn limits(tx: &mut Tx<'_>, machine: MachineId, now: &HarnessLimits) -> Result<()> {
    let at = tx.now().as_millisecond();
    if !usage_limits_store::save(tx.connection(), machine, &now.harness, &now.pools, at)? {
        return Ok(());
    }
    tx.publish(NewEvent {
        topic: format!("machine:{machine}"),
        kind: "usage.limits_changed",
        actor: None,
        data: json!({ "harness": now.harness }),
    })
}
