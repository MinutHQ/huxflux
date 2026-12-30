use huxflux_kernel::{Result, TrackerId};
use rusqlite::Connection;

use crate::{
    trackers_model::{Overview, Trouble},
    trackers_store,
    trackers_tracker::{TrackerErrorKind, Trackers},
};

pub fn overview(connection: &Connection, trackers: &Trackers) -> Result<Overview> {
    let connections = trackers_store::connections(connection)?;
    let connections = connections.into_iter().map(crate::trackers_saved::Saved::shown).collect();
    Ok(Overview { trackers: trackers.describe(), connections })
}

/// Connections that need another key, with the name of their tracker.
pub fn signed_out(connection: &Connection) -> Result<Vec<(TrackerId, String, Trouble)>> {
    let is_out = |problem: &Trouble| problem.code == TrackerErrorKind::NotSignedIn.code();
    let connections = trackers_store::connections(connection)?.into_iter();
    let out =
        connections.filter_map(|saved| Some((saved.id, saved.tracker, saved.state.problem.filter(is_out)?)));
    Ok(out.collect())
}
