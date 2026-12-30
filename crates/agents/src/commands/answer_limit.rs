use huxflux_kernel::{AgentId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    agents_model::agent_not_found,
    agents_store,
    agents_usage::{LimitChoice, UsageLimit, no_limit},
    agents_usage_flow::{continue_work, save},
    agents_usage_store,
    agents_versions_flow::check_not_moving,
};

/// What an agent does that a usage limit holds up. Only the user can choose, because it is their plan.
pub fn answer_limit(tx: &mut Tx<'_>, caller: Caller, id: AgentId, choice: LimitChoice) -> Result<()> {
    caller.require_user()?;
    agents_store::agent(tx.connection(), id)?.ok_or_else(agent_not_found)?;
    check_not_moving(tx, id)?;
    let limit = agents_usage_store::limit(tx.connection(), id)?.ok_or_else(no_limit)?;
    match choice {
        LimitChoice::Wait => save(tx, id, &limit.wait()?),
        LimitChoice::StopWaiting => save(tx, id, &UsageLimit { waiting: false, ..limit }),
        LimitChoice::TryNow => continue_work(tx, id),
    }
}
