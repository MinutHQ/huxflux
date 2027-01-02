//! Gets a pull request reviewed: whether it is ready, and who is to look at it again.

use std::collections::BTreeMap;

use huxflux_kernel::{Error, PullId, Result};
use huxflux_policy::Caller;
use huxflux_store::Store;

use crate::{
    pulls_answers::publish_by,
    pulls_ask::{ask, known, require},
    pulls_code_hosts::CodeHosts,
    pulls_host::{HostCapability, Request, Review, ReviewState},
    pulls_merged::read_soon,
    pulls_model::pull_not_found,
    pulls_store,
};

const MOST_REVIEWERS: usize = 50;

/// Ready for review, or back to a draft.
pub async fn set_draft(
    store: &Store,
    hosts: &CodeHosts,
    caller: Caller,
    id: PullId,
    is_draft: bool,
) -> Result<()> {
    caller.require_user()?;
    let place = known(store, hosts, id).await?;
    require(&place.host, HostCapability::SetDraft)?;
    if !place.record.is_open() {
        return Err(Error::conflict("pull_closed", "It is closed."));
    }
    let answer = place.host.set_draft(&place.repository, place.number, is_draft);
    let summary = ask(store, &place.host, Request::SetDraft, answer).await?;
    let save = move |tx: &mut huxflux_store::Tx<'_>| {
        let mut pull = pulls_store::pull(tx.connection(), id)?.ok_or_else(pull_not_found)?;
        if pull.update(&summary, tx.now().as_millisecond()) {
            pulls_store::save_pull(tx.connection(), &pull)?;
            publish_by(tx, pull, Some(caller.name()))?;
        }
        read_soon(tx, id, Some(&caller.name()))
    };
    store.write(save).await
}

/// Asks these people, or without names everyone whose last word was not an approval. Returns who was asked.
pub async fn ask_reviewers(
    store: &Store,
    hosts: &CodeHosts,
    caller: Caller,
    id: PullId,
    names: Option<Vec<String>>,
) -> Result<Vec<String>> {
    caller.require_user()?;
    let place = known(store, hosts, id).await?;
    require(&place.host, HostCapability::AskReviewers)?;
    let reviews = place.record.details.as_ref().map(|details| details.reviews.as_slice());
    let mut names = names.unwrap_or_else(|| not_convinced(reviews.unwrap_or_default()));
    names.retain(|name| !name.trim().is_empty());
    if names.is_empty() {
        let text = "Nobody waits to look at it again. Name whom to ask.";
        return Err(Error::conflict("nobody_to_ask", text));
    }
    if names.len() > MOST_REVIEWERS {
        return Err(Error::invalid("too_many_reviewers", "Ask at most 50 people."));
    }
    let answer = place.host.ask_reviewers(&place.repository, place.number, &names);
    ask(store, &place.host, Request::AskReviewers, answer).await?;
    store.write(move |tx| read_soon(tx, id, Some(&caller.name()))).await?;
    Ok(names)
}

/// Those who wanted changes, or whose review no longer counts.
fn not_convinced(reviews: &[Review]) -> Vec<String> {
    let mut last = BTreeMap::new();
    for review in reviews.iter().filter(|review| !review.author.is_own) {
        if !matches!(review.state, ReviewState::Commented | ReviewState::Unknown) {
            last.insert(&review.author.name, review.state);
        }
    }
    last.retain(|_, state| *state != ReviewState::Approved);
    last.into_keys().cloned().collect()
}
