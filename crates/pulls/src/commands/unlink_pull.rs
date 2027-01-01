use huxflux_kernel::{AgentId, PullId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{pulls_answers::publish_link, pulls_events::PullEvent, pulls_model::pull_not_found, pulls_store};

/// The agent hears nothing more about it, and it isn't found again.
pub fn unlink_pull(tx: &mut Tx<'_>, caller: Caller, pull: PullId, agent: AgentId) -> Result<()> {
    caller.require_user()?;
    pulls_store::pull(tx.connection(), pull)?.ok_or_else(pull_not_found)?;
    let links = pulls_store::links(tx.connection(), pull)?;
    if !links.iter().any(|(link, _)| link.agent == agent) {
        return Ok(());
    }
    pulls_store::choose_link(tx.connection(), pull, agent, false, tx.now().as_millisecond())?;
    publish_link(tx, pull, &PullEvent::Unlinked { agent }, Some(caller.name()))
}
