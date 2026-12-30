use huxflux_kernel::{AgentId, Result};
use huxflux_machines::send_command;
use huxflux_policy::Caller;
use huxflux_protocol::{STOP_TURN, StopTurn};
use huxflux_store::Tx;

use crate::{
    agents_flow::change_turn,
    agents_model::{agent_not_found, check_can_stop},
    agents_queries::leads,
    agents_store,
    agents_turn::{Change, TurnState},
};

/// Ends the current turn. Messages in the queue are kept, and the next one starts a new turn.
pub fn stop_agent(tx: &mut Tx<'_>, caller: Caller, id: AgentId) -> Result<()> {
    let agent = agents_store::agent(tx.connection(), id)?.ok_or_else(agent_not_found)?;
    let leads = match caller {
        Caller::User => false,
        Caller::Agent(subject) => leads(tx.connection(), subject.agent, id)?,
    };
    check_can_stop(caller, &agent, leads)?;
    let Some(turn) = agents_store::active_turn(tx.connection(), id)? else {
        return Ok(());
    };
    if !matches!(turn.state, TurnState::Queued | TurnState::Stopping) {
        let stop = serde_json::to_value(StopTurn { turn: turn.id })?;
        let command = send_command(tx, agent.machine, STOP_TURN, stop)?;
        agents_store::set_stop_command(tx.connection(), turn.id, command)?;
    }
    change_turn(tx, &turn, Change::StopRequested, None)
}
