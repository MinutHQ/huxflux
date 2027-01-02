use huxflux_agents::agent;
use huxflux_kernel::{AgentId, PullId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    pulls_answers::publish_link,
    pulls_code_hosts::PullAddress,
    pulls_events::PullEvent,
    pulls_model::{PullRecord, Wanted},
    pulls_reactions::ask_soon,
    pulls_store,
};

/// For a pull request that can't be found from what the agent published.
pub fn link_pull(tx: &mut Tx<'_>, caller: Caller, id: AgentId, address: PullAddress) -> Result<PullId> {
    caller.require_user()?;
    agent(tx.connection(), id)?;
    let place = pulls_store::place(tx.connection(), &address.host, &address.repository)?.unwrap_or_default();
    let repository = place.current.clone().unwrap_or(address.repository);
    let address = PullAddress { repository, ..address };
    let known = pulls_store::pulls_in(tx.connection(), &address.host, &address.repository)?;
    let known = known.into_iter().find(|pull| pull.number == address.number);
    let mut pull = known.unwrap_or_else(|| PullRecord::new(address));
    pull.wanted = Wanted::ByUser;
    pulls_store::save_pull(tx.connection(), &pull)?;
    pulls_store::choose_link(tx.connection(), pull.id, id, true, tx.now().as_millisecond())?;
    ask_soon(tx, &pull.host, &pull.repository)?;
    publish_link(tx, pull.id, &PullEvent::Linked { agent: id }, Some(caller.name()))?;
    Ok(pull.id)
}
