use huxflux_kernel::{AgentId, PullId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    commands::link_pull::link_pull, pulls_answers::publish, pulls_code_hosts::PullAddress,
    pulls_host::Summary, pulls_model::pull_not_found, pulls_store,
};

/// One that the user has just opened. It belongs to the agent whose work it is, and is read soon.
pub(crate) fn add_opened(
    tx: &mut Tx<'_>,
    caller: Caller,
    agent: AgentId,
    address: PullAddress,
    summary: &Summary,
) -> Result<PullId> {
    let id = link_pull(tx, caller, agent, address)?;
    let mut pull = pulls_store::pull(tx.connection(), id)?.ok_or_else(pull_not_found)?;
    if pull.update(summary, tx.now().as_millisecond()) {
        pulls_store::save_pull(tx.connection(), &pull)?;
        publish(tx, pull)?;
    }
    Ok(id)
}
