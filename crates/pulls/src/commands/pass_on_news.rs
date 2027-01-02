use huxflux_agents::tell_agent;
use huxflux_kernel::{AgentId, Error, PullId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    pulls_answers::publish,
    pulls_code_hosts::CodeHosts,
    pulls_model::pull_not_found,
    pulls_news::{message, news},
    pulls_store,
};

/// Sends the agent something that was held back. `item` is from the pull request's `held`.
pub fn pass_on_news(
    tx: &mut Tx<'_>,
    caller: Caller,
    hosts: &CodeHosts,
    pull: PullId,
    agent: AgentId,
    item: &str,
) -> Result<()> {
    caller.require_user()?;
    let pull = pulls_store::pull(tx.connection(), pull)?.ok_or_else(pull_not_found)?;
    let gone = || Error::not_found("news_not_found", "This is no longer news for this agent.");
    let links = pulls_store::links(tx.connection(), pull.id)?;
    let (_, since_ms) = links.into_iter().find(|(link, _)| link.agent == agent).ok_or_else(gone)?;
    let details = pull.details.as_ref().ok_or_else(gone)?;
    let all = news(details, pull.commit_at_ms, since_ms, tx.now().as_millisecond());
    let one = all.into_iter().find(|one| one.key == item).ok_or_else(gone)?;
    if !pulls_store::add_told(tx.connection(), pull.id, agent, item)? {
        return Ok(());
    }
    let host = hosts.describe().into_iter().find(|host| host.id == pull.host);
    let word = host.map_or_else(|| "pull request".into(), |host| host.pull);
    let told = tell_agent(tx, agent, format!("pull:{}", pull.id), message(&word, details, &[one]))?;
    told.ok_or_else(|| Error::conflict("agent_unavailable", "This agent can't work anymore."))?;
    publish(tx, pull)
}
