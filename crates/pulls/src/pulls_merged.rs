//! What the hub remembers about the user's merges, and what follows from one.

use huxflux_kernel::{AgentId, Error, PullId, Result};
use huxflux_store::{NewEvent, Tx};

use crate::{
    pulls_answers::{note_merged, publish_by},
    pulls_events::PullEvent,
    pulls_host::{PullState, Summary},
    pulls_merge::{MergeProgress, UserMerge, busy_until_ms},
    pulls_merges_store::{delete_merge, merge, save_merge},
    pulls_model::{PullRecord, Wanted, pull_not_found},
    pulls_schedule::MINUTE_MS,
    pulls_store,
};

/// What else follows once the user has merged all pull requests of an agent. It gets the commits that were merged.
pub type AfterMerge = fn(&mut Tx<'_>, AgentId, &[String]) -> Result<()>;

fn find(tx: &Tx<'_>, id: PullId) -> Result<PullRecord> {
    pulls_store::pull(tx.connection(), id)?.ok_or_else(pull_not_found)
}

/// Before the host is asked, so that a lost answer is not a lost merge, and two at once are not two merges.
/// False if it was merged since the host was asked how it is.
pub(crate) fn start(tx: &mut Tx<'_>, id: PullId, asked: &UserMerge) -> Result<bool> {
    let now_ms = tx.now().as_millisecond();
    if let Some((before, busy_until_ms)) = merge(tx.connection(), id)? {
        if busy_until_ms > now_ms {
            return Err(Error::conflict("already_merging", "It is being merged. Wait for the result."));
        }
        if before.progress == MergeProgress::Merged && before.commit == asked.commit {
            return Ok(false);
        }
    }
    save_merge(tx.connection(), id, asked, busy_until_ms(now_ms))?;
    Ok(true)
}

/// The host refused, so nothing happened. What is shown may be too old, so it is read again.
pub(crate) fn failed(tx: &mut Tx<'_>, id: PullId) -> Result<()> {
    delete_merge(tx.connection(), id)?;
    read_soon(tx, id, None)
}

/// It isn't merged yet, as far as is known.
pub(crate) fn joined(tx: &mut Tx<'_>, by: &str, id: PullId, progress: MergeProgress) -> Result<()> {
    if let Some((asked, _)) = merge(tx.connection(), id)? {
        save_merge(tx.connection(), id, &UserMerge { progress, ..asked }, 0)?;
    }
    publish_by(tx, find(tx, id)?, Some(by.into()))?;
    read_soon(tx, id, Some(by))
}

pub(crate) fn read_soon(tx: &mut Tx<'_>, id: PullId, by: Option<&str>) -> Result<()> {
    let mut pull = find(tx, id)?;
    pull.wanted = Wanted::ByUser;
    pulls_store::save_pull(tx.connection(), &pull)?;
    let topic = format!("pull:{id}");
    tx.publish(NewEvent::new(topic, by.map(Into::into), &PullEvent::Asked {})?)
}

/// The host said that it is merged. Everything that depends on it changes now, not when it is read again.
pub(crate) fn merged(
    tx: &mut Tx<'_>,
    by: &str,
    id: PullId,
    summary: &Summary,
    after: Option<AfterMerge>,
) -> Result<()> {
    let mut pull = find(tx, id)?;
    let was_merged = pull.summary.as_ref().is_some_and(|known| known.state == PullState::Merged);
    if !was_merged {
        let now_ms = tx.now().as_millisecond();
        let known = pull.summary.as_ref().map_or(0, |known| known.updated_at_ms);
        let summary = Summary {
            state: PullState::Merged,
            closed_at_ms: summary.closed_at_ms.or(Some(now_ms)),
            updated_at_ms: summary.updated_at_ms.max(known),
            ..summary.clone()
        };
        pull.update(&summary, now_ms);
        if let Some(details) = &mut pull.details {
            details.summary = pull.summary.clone().unwrap_or(summary);
        }
        pulls_store::save_pull(tx.connection(), &pull)?;
        note_merged(tx, None, &pull)?;
    }
    if settle(tx, &pull, false, after)? || !was_merged {
        publish_by(tx, pull, Some(by.into()))?;
    }
    Ok(())
}

/// After every answer of the host: whether what the user asked for has come true, or came to nothing.
/// True if that is new.
pub(crate) fn settle(
    tx: &mut Tx<'_>,
    pull: &PullRecord,
    is_queued: bool,
    after: Option<AfterMerge>,
) -> Result<bool> {
    let Some(summary) = &pull.summary else { return Ok(false) };
    let Some((asked, busy_until_ms)) = merge(tx.connection(), pull.id)? else { return Ok(false) };
    if asked.progress == MergeProgress::Merged {
        return Ok(false);
    }
    if summary.state == PullState::Merged && summary.commit == asked.commit {
        let done = UserMerge { progress: MergeProgress::Merged, ..asked };
        save_merge(tx.connection(), pull.id, &done, 0)?;
        if let Some(after) = after {
            follow_up(tx, pull.id, after)?;
        }
        return Ok(true);
    }
    // The answer can be from before the request.
    let now_ms = tx.now().as_millisecond();
    let is_recent = busy_until_ms > now_ms || now_ms - asked.at_ms < MINUTE_MS;
    if summary.state.is_open() && (is_queued || is_recent) {
        return Ok(false);
    }
    delete_merge(tx.connection(), pull.id)?;
    Ok(true)
}

fn follow_up(tx: &mut Tx<'_>, id: PullId, after: AfterMerge) -> Result<()> {
    for (link, _) in pulls_store::links(tx.connection(), id)? {
        let all = pulls_store::pulls_of(tx.connection(), link.agent)?;
        if all.iter().any(PullRecord::is_open) {
            continue;
        }
        let summaries = all.into_iter().filter_map(|pull| pull.summary);
        let done = summaries.filter(|summary| summary.state == PullState::Merged);
        after(tx, link.agent, &done.map(|summary| summary.commit).collect::<Vec<_>>())?;
    }
    Ok(())
}
