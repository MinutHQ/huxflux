//! Merges for the user. What stands in the way is read right before, and the host is told exactly what to merge.

use std::{collections::BTreeSet, sync::Arc, time::Duration};

use huxflux_kernel::{Error, PullId, Result};
use huxflux_policy::Caller;
use huxflux_store::Store;
use serde::{Deserialize, Serialize};
use tokio::time::sleep;
use utoipa::ToSchema;

use crate::{
    pulls_ask::{Known, LONGEST_REQUEST, ask, known, refused, require, send},
    pulls_blockers::{MergeMethod, MergeOptions, MergeOrder, MergeState, Merging, Requirement, allowed},
    pulls_code_hosts::CodeHosts,
    pulls_host::{CodeHost, HostCapability, HostErrorKind, PullState, Request, Summary},
    pulls_merged::{failed, joined, merged, start},
};

const LONGEST_TITLE: usize = 1000;
const LONGEST_TEXT: usize = 60_000;
const FIRST_WAIT: Duration = Duration::from_millis(250);

/// How the user wants to merge.
#[derive(Clone, Debug, Deserialize, ToSchema)]
pub struct MergePull {
    /// The commit that the user saw. It is refused if there is a newer one.
    pub commit: String,
    /// Without it, the usual way of the repository.
    pub method: Option<MergeMethod>,
    /// Of the commit that the merge makes. Without it, or in a merge queue, the host's own.
    pub title: Option<String>,
    pub text: Option<String>,
    /// Deletes the line on the code host after the merge. The workspace stays as it is.
    #[serde(default)]
    pub delete_line: bool,
    /// Merges past what the repository requires. Only if the user agreed to skip exactly these, by the `id` of each.
    pub skip_requirements: Option<BTreeSet<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = PullMergeProgress)]
pub enum MergeProgress {
    /// The host is still at it, or its answer was lost.
    Asked,
    /// The host merges it once it is its turn.
    Queued,
    Merged,
}

/// What the user asked for from here, and what came of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct UserMerge {
    pub progress: MergeProgress,
    pub commit: String,
    pub method: MergeMethod,
    /// What the repository requires and the user chose to go without.
    pub skipped: Vec<Requirement>,
    pub by: String,
    pub at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = PullMerged)]
pub struct MergeOutcome {
    pub progress: MergeProgress,
    /// Whether the line is gone. Empty if that wasn't asked for.
    pub is_line_deleted: Option<bool>,
    /// Why the line is still there.
    pub problem: Option<String>,
}

/// Asks the host what a merge needs now.
pub async fn merge_options(
    store: &Store,
    hosts: &CodeHosts,
    caller: Caller,
    id: PullId,
) -> Result<MergeOptions> {
    caller.require_user()?;
    let place = known(store, hosts, id).await?;
    require(&place.host, HostCapability::Merge)?;
    Ok(state(store, &place).await?.options(&place.host.describe().capabilities))
}

async fn state(store: &Store, place: &Known) -> Result<MergeState> {
    let answer = place.host.merge_state(&place.repository, place.number);
    ask(store, &place.host, Request::MergeState, answer).await
}

/// Safe to repeat: one that is merged already, or on its way, isn't merged again.
pub async fn merge_pull(
    store: &Store,
    hosts: &CodeHosts,
    caller: Caller,
    id: PullId,
    wanted: MergePull,
) -> Result<MergeOutcome> {
    caller.require_user()?;
    let is_long = |text: &Option<String>, most| text.as_ref().is_some_and(|text| text.len() > most);
    if is_long(&wanted.title, LONGEST_TITLE) || is_long(&wanted.text, LONGEST_TEXT) {
        return Err(Error::invalid("invalid_merge", "The text can have at most 60 KB."));
    }
    let place = known(store, hosts, id).await?;
    require(&place.host, HostCapability::Merge)?;
    if wanted.skip_requirements.is_some() {
        require(&place.host, HostCapability::MergePastRequirements)?;
    }
    if wanted.delete_line {
        require(&place.host, HostCapability::DeleteLine)?;
    }
    let state = state(store, &place).await?;
    let (summary, commit) = (state.summary.clone(), wanted.commit.clone());
    let progress = if summary.state == PullState::Merged && summary.commit == commit {
        let after = hosts.after_merge();
        store.write(move |tx| merged(tx, &caller.name(), id, &summary, after)).await?;
        MergeProgress::Merged
    } else {
        merge(store, hosts, caller, &place, &state, &wanted).await?
    };
    let problem = match progress {
        _ if !wanted.delete_line => None,
        MergeProgress::Merged => delete_line(store, &place.host, &state.summary).await,
        _ => Some("The line stays, because it isn't merged yet.".into()),
    };
    let is_line_deleted = wanted.delete_line.then_some(problem.is_none());
    Ok(MergeOutcome { progress, is_line_deleted, problem })
}

async fn merge(
    store: &Store,
    hosts: &CodeHosts,
    caller: Caller,
    place: &Known,
    state: &MergeState,
    wanted: &MergePull,
) -> Result<MergeProgress> {
    let options = state.options(&place.host.describe().capabilities);
    let skipped = allowed(&options, &wanted.commit, wanted.skip_requirements.as_ref())?;
    let method = match (wanted.method, options.usual) {
        (Some(method), _) if options.methods.contains(&method) => method,
        (None, Some(usual)) => usual,
        _ => return Err(Error::conflict("method_not_allowed", "The repository doesn't allow this way.")),
    };
    if state.is_queued && skipped.is_empty() {
        return Ok(MergeProgress::Queued);
    }
    let order = MergeOrder {
        commit: wanted.commit.clone(),
        method,
        title: wanted.title.clone(),
        text: wanted.text.clone(),
        joins_queue: options.joins_queue && skipped.is_empty(),
        skip_requirements: !skipped.is_empty(),
    };
    let (id, now_ms) = (place.id, store.clock.now().as_millisecond());
    let (commit, by) = (order.commit.clone(), caller.name());
    let asked = UserMerge { progress: MergeProgress::Asked, commit, method, skipped, by, at_ms: now_ms };
    if !store.write(move |tx| start(tx, id, &asked)).await? {
        return Ok(MergeProgress::Merged);
    }

    let host = &place.host;
    let mut answer =
        send(store, host, Request::Merge, host.merge(&place.repository, place.number, &order)).await?;
    let (mut pause, mut spent) = (Duration::ZERO, Duration::ZERO);
    while let Ok(Merging::Pending(ticket)) = &answer
        && spent <= hosts.patience()
    {
        sleep(pause).await;
        spent += pause;
        pause = (pause * 2).max(FIRST_WAIT);
        let progress = host.merging(&place.repository, place.number, ticket);
        match send(store, host, Request::Merge, progress).await? {
            // It isn't known whether it is merged, but it was asked for.
            Err(error) if error.kind == HostErrorKind::Unavailable => {}
            next => answer = next,
        }
    }
    match answer {
        Ok(Merging::Merged) => {
            let (summary, after) = (state.summary.clone(), hosts.after_merge());
            store.write(move |tx| merged(tx, &caller.name(), id, &summary, after)).await?;
            Ok(MergeProgress::Merged)
        }
        Ok(Merging::Queued) => {
            store.write(move |tx| joined(tx, &caller.name(), id, MergeProgress::Queued)).await?;
            Ok(MergeProgress::Queued)
        }
        Ok(Merging::Pending(_)) => {
            store.write(move |tx| joined(tx, &caller.name(), id, MergeProgress::Asked)).await?;
            Ok(MergeProgress::Asked)
        }
        Err(error) if error.kind == HostErrorKind::Unavailable => {
            store.write(move |tx| joined(tx, &caller.name(), id, MergeProgress::Asked)).await?;
            Err(refused(error))
        }
        Err(error) => {
            store.write(move |tx| failed(tx, id)).await?;
            Err(refused(error))
        }
    }
}

/// Returns why it is still there. The merge is done either way.
async fn delete_line(store: &Store, host: &Arc<dyn CodeHost>, summary: &Summary) -> Option<String> {
    let Some(from) = summary.from.as_ref().filter(|_| summary.line != summary.base) else {
        return Some("The line can't be deleted from here.".into());
    };
    let answer = host.delete_line(from, &summary.line, &summary.commit);
    ask(store, host, Request::DeleteLine, answer).await.err().map(|error| error.message().to_owned())
}

/// A request can take this long before another one is allowed.
pub(crate) fn busy_until_ms(now_ms: i64) -> i64 {
    now_ms + i64::try_from(LONGEST_REQUEST.as_millis()).unwrap_or(i64::MAX)
}
