//! What an answer of a code host changes, and which agents are told.

use huxflux_agents::{agent_in, is_active, tell_agent, work_finished, work_goes_on, work_merged};
use huxflux_kernel::{AgentId, PullId, Result};
use huxflux_store::{NewEvent, Tx};
use huxflux_workspaces::work_in;

use crate::{
    pulls_code_hosts::PullAddress,
    pulls_events::PullEvent,
    pulls_host::{Changes, CheckState, Description, Details, FoundRepository, PullState, Summary},
    pulls_match::{Published, waiting_since, worked_on_since},
    pulls_merged::{AfterMerge, settle},
    pulls_model::{PullRecord, Trouble, Wanted},
    pulls_news::{message, news},
    pulls_news_store::add_not_told,
    pulls_queries::{held_because, is_turned_off, view},
    pulls_reactions::ask_soon,
    pulls_schedule::{MINUTE_MS, Situation, next_read},
    pulls_store::{self, Place},
};

/// Checks can start and end without any other change.
const READ_AGAIN_MS: i64 = 15 * MINUTE_MS;
/// How long a new commit is expected to get checks.
const CHECKS_START_MS: i64 = 2 * MINUTE_MS;

pub(crate) fn found_repository(
    tx: &mut Tx<'_>,
    host: &str,
    place: Place,
    found: FoundRepository,
) -> Result<()> {
    let FoundRepository { name, parent, .. } = found;
    let was_renamed = name != place.name;
    if was_renamed {
        ask_soon(tx, host, &name)?;
        move_pulls(tx, host, &place.name, &name)?;
    }
    if let Some(parent) = &parent {
        ask_soon(tx, host, parent)?;
    }
    let next_at_ms = place.next_at_ms.filter(|_| !was_renamed);
    let place = Place { current: Some(name), parent, next_at_ms, ..place };
    pulls_store::save_place(tx.connection(), host, &place)
}

/// Links that the user made with the old name stay.
fn move_pulls(tx: &mut Tx<'_>, host: &str, from: &str, to: &str) -> Result<()> {
    let known = pulls_store::pulls_in(tx.connection(), host, to)?;
    for mut pull in pulls_store::pulls_in(tx.connection(), host, from)? {
        if let Some(same) = known.iter().find(|known| known.number == pull.number) {
            pulls_store::move_links(tx.connection(), pull.id, same.id)?;
            pulls_store::delete_pull(tx.connection(), pull.id)?;
        } else {
            to.clone_into(&mut pull.repository);
            pulls_store::save_pull(tx.connection(), &pull)?;
        }
    }
    Ok(())
}

pub(crate) fn changed(
    tx: &mut Tx<'_>,
    host: &str,
    place: &Place,
    changes: &Changes,
    after: Option<AfterMerge>,
) -> Result<()> {
    let now_ms = tx.now().as_millisecond();
    let known = pulls_store::pulls_in(tx.connection(), host, &place.name)?;
    let work = work_for(tx, host, &place.name)?;
    let is_known = |summary: &&Summary| known.iter().any(|pull| pull.number == summary.number);
    let new = changes.pulls.iter().filter(|summary| !is_known(summary)).map(|summary| {
        let address =
            PullAddress { host: host.into(), repository: place.name.clone(), number: summary.number };
        PullRecord::new(address)
    });
    let mut pulls: Vec<_> = new.collect();
    let new = pulls.len();
    pulls.extend(known);
    let (mut is_changed, mut earlier) = (Vec::new(), Vec::new());
    for pull in &mut pulls {
        let before = pull.summary.clone();
        if let Some(summary) = changes.pulls.iter().find(|summary| summary.number == pull.number) {
            pull.update(summary, now_ms);
        }
        is_changed.push(before != pull.summary);
        earlier.push(before);
    }
    let all: Vec<_> = pulls.iter().filter_map(|pull| pull.summary.clone()).collect();
    // A pull request that wasn't listed can have changed too, unless the host was only asked what is new.
    let is_complete = changes.is_complete && place.cursor.is_some();
    let mut settled = Vec::new();
    for (index, (mut pull, is_changed)) in pulls.into_iter().zip(is_changed).enumerate() {
        let is_listed = changes.pulls.iter().any(|summary| summary.number == pull.number);
        let found = found_links(&pull, &all, &work);
        if index < new && found.is_empty() {
            continue;
        }
        if is_changed {
            pulls_store::save_pull(tx.connection(), &pull)?;
        }
        let is_settled = !pull.is_open() && settle(tx, &pull, false, after)?;
        let is_linked = add_links(tx, &pull, &found)?;
        let links = pulls_store::links(tx.connection(), pull.id)?;
        let is_old = pull.is_open()
            && (!(is_listed || is_complete)
                || checks_since(&pull, now_ms).is_some()
                || pull.read_at_ms.is_none_or(|read| now_ms - read >= READ_AGAIN_MS));
        if !links.is_empty() && (is_changed || is_linked || is_old) {
            pull.wanted = pull.wanted.max(Wanted::InBackground);
            pulls_store::save_pull(tx.connection(), &pull)?;
        }
        if is_changed {
            settled.push((earlier.get(index).cloned().flatten(), pull.clone()));
        }
        if is_changed || is_linked || is_settled {
            publish(tx, pull)?;
        }
    }
    // Once all of them are known, because another one of the same agent can be open.
    settled.iter().try_for_each(|(before, pull)| note_merged(tx, before.as_ref(), pull))
}

fn found_links(
    pull: &PullRecord,
    all: &[Summary],
    work: &[(AgentId, Vec<Published>)],
) -> Vec<(AgentId, i64)> {
    let Some(summary) = &pull.summary else { return Vec::new() };
    let since =
        |(agent, work): &(AgentId, Vec<Published>)| Some((*agent, worked_on_since(summary, all, work)?));
    work.iter().filter_map(since).collect()
}

/// True if one of them is new.
fn add_links(tx: &mut Tx<'_>, pull: &PullRecord, found: &[(AgentId, i64)]) -> Result<bool> {
    let mut is_new = false;
    for (agent, since_ms) in found {
        if pulls_store::add_found_link(tx.connection(), pull.id, *agent, *since_ms)? {
            is_new = true;
            publish_link(tx, pull.id, &PullEvent::Linked { agent: *agent }, None)?;
            if pull.is_open() {
                work_goes_on(tx, *agent)?;
            }
        }
    }
    Ok(is_new)
}

/// What each agent published that can have a pull request in this repository.
fn work_for(tx: &Tx<'_>, host: &str, repository: &str) -> Result<Vec<(AgentId, Vec<Published>)>> {
    let mut all: Vec<(AgentId, Vec<Published>)> = Vec::new();
    for (workspace, address, repository) in pulls_store::sources(tx.connection(), host, repository)? {
        let Some(agent) = agent_in(tx.connection(), workspace)? else { continue };
        let published = work_in(tx.connection(), workspace)?.published;
        let here = published.into_iter().filter(|one| one.address == address).map(|one| Published {
            repository: repository.clone(),
            line: one.line,
            commits: one.commits,
            first_at_ms: one.first_at_ms,
            last_at_ms: one.last_at_ms,
        });
        match all.iter_mut().find(|(known, _)| *known == agent) {
            Some((_, work)) => work.extend(here),
            None => all.push((agent, here.collect())),
        }
    }
    Ok(all)
}

pub(crate) fn detailed(
    tx: &mut Tx<'_>,
    host: &Description,
    repository: &str,
    numbers: &[u64],
    details: &[Details],
    after: Option<AfterMerge>,
) -> Result<()> {
    let now_ms = tx.now().as_millisecond();
    for mut pull in pulls_store::pulls_in(tx.connection(), &host.id, repository)? {
        if !numbers.contains(&pull.number) {
            continue;
        }
        let before = (pull.summary.clone(), pull.details.clone(), pull.problem.clone());
        pull.wanted = Wanted::No;
        pull.read_at_ms = Some(now_ms);
        if let Some(details) = details.iter().find(|details| details.summary.number == pull.number) {
            pull.problem = None;
            if pull.update(&details.summary, now_ms) {
                pull.details = Some(details.clone());
            }
        } else {
            let message = format!("The code host has no {} with this number.", host.pull);
            pull.problem = Some(Trouble { code: "not_found".into(), message });
        }
        pulls_store::save_pull(tx.connection(), &pull)?;
        let is_queued = pull.details.as_ref().is_some_and(|details| details.merge.is_queued);
        let is_settled = pull.problem.is_none() && settle(tx, &pull, is_queued, after)?;
        tell(tx, &host.pull, &pull)?;
        note_merged(tx, before.0.as_ref(), &pull)?;
        if is_settled || before != (pull.summary.clone(), pull.details.clone(), pull.problem.clone()) {
            publish(tx, pull)?;
        } else {
            let read = PullEvent::Read { read_at_ms: now_ms };
            tx.publish(NewEvent::new(format!("pull:{}", pull.id), None, &read)?)?;
        }
    }
    Ok(())
}

/// Marks news as told in the transaction that saves the message, so that none is lost or repeated.
/// A bot and a worker that wrote each other a lot can go on, because something came of it.
pub(crate) fn note_merged(tx: &mut Tx<'_>, before: Option<&Summary>, pull: &PullRecord) -> Result<()> {
    let is_merged = |summary: &Summary| summary.state == PullState::Merged;
    if before.is_some_and(is_merged) || !pull.summary.as_ref().is_some_and(is_merged) {
        return Ok(());
    }
    let merged_at_ms = pull.summary.as_ref().and_then(|summary| summary.closed_at_ms);
    for (link, since_ms) in pulls_store::links(tx.connection(), pull.id)? {
        if !is_active(tx.connection(), link.agent)? {
            continue;
        }
        work_finished(tx, link.agent)?;
        // An older one can be linked to a chat that goes on with it.
        let is_new = merged_at_ms.is_none_or(|at_ms| at_ms >= since_ms);
        if is_new && !pulls_store::pulls_of(tx.connection(), link.agent)?.iter().any(PullRecord::is_open) {
            work_merged(tx, link.agent)?;
        }
    }
    Ok(())
}

fn tell(tx: &mut Tx<'_>, word: &str, pull: &PullRecord) -> Result<()> {
    let Some(details) = &pull.details else { return Ok(()) };
    let links = pulls_store::links(tx.connection(), pull.id)?;
    for (link, since_ms) in &links {
        if !is_active(tx.connection(), link.agent)? {
            continue;
        }
        let mut new = Vec::new();
        for one in news(details, pull.commit_at_ms, *since_ms, tx.now().as_millisecond()) {
            if held_because(tx.connection(), &links, one.from)?.is_some() {
                continue;
            }
            if is_turned_off(tx.connection(), pull.id, link.agent, &one)? {
                // Turning it on again must not wake every agent with old news.
                add_not_told(tx.connection(), pull.id, link.agent, &one.key)?;
            } else if pulls_store::add_told(tx.connection(), pull.id, link.agent, &one.key)? {
                new.push(one);
            }
        }
        if !new.is_empty() {
            tell_agent(tx, link.agent, format!("pull:{}", pull.id), message(word, details, &new))?;
        }
    }
    Ok(())
}

/// When to read a repository again, after everything that is known now.
pub(crate) fn next_time(tx: &Tx<'_>, host: &str, name: &str, read_at_ms: i64) -> Result<Option<i64>> {
    let now_ms = tx.now().as_millisecond();
    let pulls = pulls_store::pulls_in(tx.connection(), host, name)?;
    let work = work_for(tx, host, name)?;
    let summaries: Vec<_> = pulls.iter().filter_map(|pull| pull.summary.clone()).collect();
    let published = work.iter().flat_map(|(_, work)| work).map(|one| one.last_at_ms).max();
    let mut now = Situation {
        read: read_at_ms,
        published,
        waiting_since: work.iter().filter_map(|(_, work)| waiting_since(&summaries, work)).max(),
        checks_since: None,
        active: None,
    };
    for pull in pulls.iter().filter(|pull| pull.is_open()) {
        if pulls_store::links(tx.connection(), pull.id)?.is_empty() {
            continue;
        }
        let updated = pull.summary.as_ref().map(|summary| summary.updated_at_ms);
        now.active = now.active.max(updated).max(Some(pull.commit_at_ms));
        now.checks_since = now.checks_since.max(checks_since(pull, now_ms));
    }
    Ok(next_read(&now))
}

/// Since when checks run, or are about to.
fn checks_since(pull: &PullRecord, now_ms: i64) -> Option<i64> {
    let details = pull.details.as_ref()?;
    let is_running = details.checks.iter().any(|check| check.state == CheckState::Pending);
    let may_start = details.checks.is_empty() && now_ms - pull.commit_at_ms < CHECKS_START_MS;
    (is_running || may_start).then_some(pull.commit_at_ms)
}

pub(crate) fn publish(tx: &mut Tx<'_>, pull: PullRecord) -> Result<()> {
    publish_by(tx, pull, None)
}

pub(crate) fn publish_by(tx: &mut Tx<'_>, pull: PullRecord, actor: Option<String>) -> Result<()> {
    let topic = format!("pull:{}", pull.id);
    // As saved, because closed ones are read without their details.
    let pull = pulls_store::pull(tx.connection(), pull.id)?.unwrap_or(pull);
    let pull = view(tx.connection(), pull)?.pull;
    tx.publish(NewEvent::new(topic, actor, &PullEvent::Changed(Box::new(pull)))?)
}

pub(crate) fn publish_link(
    tx: &mut Tx<'_>,
    pull: PullId,
    happened: &PullEvent,
    actor: Option<String>,
) -> Result<()> {
    tx.publish(NewEvent::new(format!("pull:{pull}"), actor, happened)?)
}
