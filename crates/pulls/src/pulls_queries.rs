use std::collections::BTreeSet;

use huxflux_agents::had_turn;
use huxflux_kernel::{AgentId, ProjectId, PullId, Result};
use huxflux_tools::members;
use rusqlite::Connection;

use crate::{
    pulls_code_hosts::CodeHosts,
    pulls_host::Description,
    pulls_merges_store,
    pulls_model::{
        Held, HeldReason, HostState, Link, Pull, PullDetails, PullRecord, Trouble, pull_not_found,
    },
    pulls_news::{From, News, PullNews, news},
    pulls_news_store, pulls_store,
};

/// Between the code host and the hub.
const CLOCKS_DIFFER_MS: i64 = 30_000;

/// Open ones first, and then the newest.
pub fn pulls(connection: &Connection) -> Result<Vec<Pull>> {
    describe(connection, pulls_store::pulls(connection)?)
}

/// Those of every agent in a project.
pub fn pulls_in_project(connection: &Connection, project: ProjectId) -> Result<Vec<Pull>> {
    let members: BTreeSet<_> = members(connection, project)?.into_iter().map(|(agent, _)| agent).collect();
    let mut pulls = pulls(connection)?;
    pulls.retain(|pull| pull.links.iter().any(|link| members.contains(&link.agent)));
    Ok(pulls)
}

/// Every pull request that the agent works on or worked on, in the same order.
pub fn pulls_of(connection: &Connection, agent: AgentId) -> Result<Vec<Pull>> {
    describe(connection, pulls_store::pulls_of(connection, agent)?)
}

pub fn pull(connection: &Connection, id: PullId) -> Result<PullDetails> {
    let pull = pulls_store::pull(connection, id)?.ok_or_else(pull_not_found)?;
    let held = held(connection, &pull)?;
    Ok(PullDetails { held, ..view(connection, pull)? })
}

fn held(connection: &Connection, pull: &PullRecord) -> Result<Vec<Held>> {
    let Some(details) = &pull.details else { return Ok(Vec::new()) };
    let links = pulls_store::links(connection, pull.id)?;
    let mut held = Vec::new();
    for (link, since_ms) in &links {
        // All of it, because the time only decides how long an agent waits for the other checks.
        for one in news(details, pull.commit_at_ms, *since_ms, i64::MAX) {
            let reason = match held_because(connection, &links, one.from)? {
                None if is_turned_off(connection, pull.id, link.agent, &one)? => Some(HeldReason::TurnedOff),
                reason => reason,
            };
            if let Some(reason) = reason
                && !pulls_store::was_told(connection, pull.id, link.agent, &one.key)?
            {
                held.push(Held { agent: link.agent, item: one.key, reason });
            }
        }
    }
    Ok(held)
}

pub fn pull_news(connection: &Connection) -> Result<PullNews> {
    pulls_news_store::pull_news(connection)
}

/// Now, or when it came.
pub(crate) fn is_turned_off(
    connection: &Connection,
    pull: PullId,
    agent: AgentId,
    news: &News,
) -> Result<bool> {
    Ok(!pull_news(connection)?.has(news.kind)
        || pulls_news_store::is_not_told(connection, pull, agent, &news.key)?)
}

/// Agents use the user's account on the code host. What it wrote counts as the user's only if none of the pull
/// request's agents was working.
pub(crate) fn held_because(
    connection: &Connection,
    links: &[(Link, i64)],
    from: From,
) -> Result<Option<HeldReason>> {
    match from {
        From::Trusted => Ok(None),
        From::Stranger => Ok(Some(HeldReason::Stranger)),
        From::OwnAccount { at_ms } => {
            for (link, _) in links {
                if had_turn(connection, link.agent, at_ms - CLOCKS_DIFFER_MS, at_ms + CLOCKS_DIFFER_MS)? {
                    return Ok(Some(HeldReason::MaybeOwn));
                }
            }
            Ok(None)
        }
    }
}

/// The code hosts that the user has to sign in to again, with why.
pub fn signed_out(connection: &Connection) -> Result<Vec<(String, Trouble)>> {
    pulls_store::signed_out(connection)
}

/// How the hub gets on with each code host.
pub fn host_states(connection: &Connection, hosts: &CodeHosts) -> Result<Vec<HostState>> {
    let state = |host: Description| -> Result<HostState> {
        let account = pulls_store::account(connection, &host.id)?;
        Ok(HostState {
            repositories: pulls_store::places_in_trouble(connection, &host.id)?,
            is_checking: pulls_store::is_checking(connection, &host.id)?,
            host,
            problem: account.problem,
            waits_until_ms: Some(account.wait_until_ms).filter(|until| *until > 0),
        })
    };
    hosts.describe().into_iter().map(state).collect()
}

fn describe(connection: &Connection, mut pulls: Vec<PullRecord>) -> Result<Vec<Pull>> {
    pulls.sort_by_key(|pull| !pull.is_open());
    pulls.into_iter().map(|pull| Ok(view(connection, pull)?.pull)).collect()
}

pub(crate) fn view(connection: &Connection, pull: PullRecord) -> Result<PullDetails> {
    let links = pulls_store::links(connection, pull.id)?;
    let merge = pulls_merges_store::merge(connection, pull.id)?.map(|(merge, _)| merge);
    Ok(pull.view(links.into_iter().map(|(link, _)| link).collect(), merge))
}
