use huxflux_kernel::{AgentId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    agents_archive_flow::end_work, agents_callers::check_can_stop, agents_flow::start_next,
    agents_model::agent_not_found, agents_queries::leads, agents_store,
};

/// Ends the current turn, or gives up what a usage limit interrupted. Messages in the queue are kept, and the next one starts a new turn.
pub fn stop_agent(tx: &mut Tx<'_>, caller: Caller, id: AgentId) -> Result<()> {
    let agent = agents_store::agent(tx.connection(), id)?.ok_or_else(agent_not_found)?;
    let leads = match caller {
        Caller::User | Caller::Outside(_) => false,
        Caller::Agent(subject) => leads(tx.connection(), subject.agent, id)?,
    };
    check_can_stop(caller, &agent, leads)?;
    let was_limited = agents_store::active_turn(tx.connection(), id)?.is_none();
    if end_work(tx, &agent)? && was_limited { start_next(tx, id) } else { Ok(()) }
}
