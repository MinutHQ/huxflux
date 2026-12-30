use huxflux_kernel::{AgentId, PullId, Result};
use rusqlite::Connection;

use crate::{
    pulls_host::Description,
    pulls_model::{CodeHosts, HostState, Pull, PullDetails, PullRecord, Trouble, pull_not_found},
    pulls_store,
};

/// Newest first.
pub fn pulls(connection: &Connection) -> Result<Vec<Pull>> {
    describe(connection, pulls_store::pulls(connection)?)
}

/// Every pull request that the agent works on or worked on.
pub fn pulls_of(connection: &Connection, agent: AgentId) -> Result<Vec<Pull>> {
    describe(connection, pulls_store::pulls_of(connection, agent)?)
}

pub fn pull(connection: &Connection, id: PullId) -> Result<PullDetails> {
    let pull = pulls_store::pull(connection, id)?.ok_or_else(pull_not_found)?;
    view(connection, pull)
}

/// The code hosts that the user has to sign in to again, with why.
pub fn signed_out(connection: &Connection) -> Result<Vec<(String, Trouble)>> {
    pulls_store::signed_out(connection)
}

pub(crate) fn host_states(connection: &Connection, hosts: &CodeHosts) -> Result<Vec<HostState>> {
    let state = |host: Description| -> Result<HostState> {
        let account = pulls_store::account(connection, &host.id)?;
        Ok(HostState {
            repositories: pulls_store::places_in_trouble(connection, &host.id)?,
            host,
            problem: account.problem,
            waits_until_ms: Some(account.wait_until_ms).filter(|until| *until > 0),
        })
    };
    hosts.describe().into_iter().map(state).collect()
}

fn describe(connection: &Connection, pulls: Vec<PullRecord>) -> Result<Vec<Pull>> {
    pulls.into_iter().map(|pull| Ok(view(connection, pull)?.pull)).collect()
}

pub(crate) fn view(connection: &Connection, pull: PullRecord) -> Result<PullDetails> {
    let links = pulls_store::links(connection, pull.id)?;
    Ok(pull.view(links.into_iter().map(|(link, _)| link).collect()))
}
