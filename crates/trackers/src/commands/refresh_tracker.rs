use huxflux_kernel::{Result, TrackerId};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    trackers_answers::publish, trackers_model::tracker_not_found, trackers_store,
    trackers_tracker::TrackerErrorKind,
};

/// Reads everything now, and tries again what failed. Never goes around the tracker's limit.
pub fn refresh_tracker(tx: &mut Tx<'_>, caller: Caller, id: TrackerId) -> Result<()> {
    caller.require_user()?;
    let mut saved = trackers_store::connection(tx.connection(), id)?.ok_or_else(tracker_not_found)?;
    let limited = TrackerErrorKind::RateLimited { until_ms: None }.code();
    if saved.state.problem.as_ref().is_none_or(|problem| problem.code != limited) {
        saved.state.wait_until_ms = 0;
    }
    saved.state.filters_next_at_ms = 0;
    for mut link in trackers_store::links(tx.connection(), id)? {
        link.state.read_at_ms = None;
        link.state.wait_until_ms = 0;
        trackers_store::save_link(tx.connection(), &link)?;
    }
    trackers_store::save_connection(tx.connection(), &saved)?;
    publish(tx, Some(caller), saved)
}
