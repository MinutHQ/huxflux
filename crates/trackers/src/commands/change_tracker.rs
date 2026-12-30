use huxflux_kernel::{Result, TrackerId};
use huxflux_policy::Caller;
use huxflux_store::Tx;
use huxflux_tasks::comments_after;

use crate::{
    trackers_answers::publish,
    trackers_model::{TrackerChange, check_settings, tracker_not_found},
    trackers_saved::{Saved, Settings, State},
    trackers_store,
};

/// The address and the account stay, so a key can't be sent somewhere else.
pub fn change_tracker(tx: &mut Tx<'_>, caller: Caller, id: TrackerId, new: TrackerChange) -> Result<()> {
    caller.require_user()?;
    let mut saved = trackers_store::connection(tx.connection(), id)?.ok_or_else(tracker_not_found)?;
    let before = saved.settings.clone();
    let settings = check_settings(Settings {
        filters: new.filters.unwrap_or(before.filters.clone()),
        sends: new.sends.unwrap_or(before.sends),
        states: new.states.unwrap_or(before.states.clone()),
    })?;
    if let Some(key) = new.key {
        saved.access.key = key;
        saved.state = State { filters_read_at_ms: saved.state.filters_read_at_ms, ..State::default() };
    }
    if settings.filters != before.filters {
        // Also issues that haven't changed for long can match now.
        saved.state.filters_read_at_ms = None;
        saved.state.filters_next_at_ms = 0;
        saved.state.search = None;
        saved.state.filter_problem = None;
    }
    saved.settings = settings;
    if (saved.settings.sends, &saved.settings.states) != (before.sends, &before.states) {
        follow_links(tx, &saved, before.sends != saved.settings.sends)?;
    }
    trackers_store::save_connection(tx.connection(), &saved)?;
    publish(tx, Some(caller), saved)
}

/// A setting counts from now on. It doesn't move issues or send what was written before.
fn follow_links(tx: &mut Tx<'_>, saved: &Saved, sends_changed: bool) -> Result<()> {
    for mut link in trackers_store::links(tx.connection(), saved.id)? {
        link.state.seen_issue = saved.settings.progress(&link.state.now);
        link.state.wait_until_ms = 0;
        if sends_changed && link.state.sending.is_none() {
            let comments = comments_after(tx.connection(), link.task, link.state.handled)?;
            link.state.handled = comments.last().map(|last| last.id).or(link.state.handled);
        }
        trackers_store::save_link(tx.connection(), &link)?;
    }
    Ok(())
}
