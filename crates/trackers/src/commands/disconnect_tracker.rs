use huxflux_kernel::{Result, TrackerId};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{commands::unlink_issue::unlink, trackers_model::tracker_not_found, trackers_store};

/// Forgets the key. The tasks stay as they are.
pub fn disconnect_tracker(tx: &mut Tx<'_>, caller: Caller, id: TrackerId) -> Result<()> {
    caller.require_user()?;
    trackers_store::connection(tx.connection(), id)?.ok_or_else(tracker_not_found)?;
    for link in trackers_store::links(tx.connection(), id)? {
        unlink(tx, link.task)?;
    }
    trackers_store::remove_connection(tx.connection(), id)?;
    tx.publish(NewEvent {
        topic: format!("tracker:{id}"),
        kind: "tracker.removed",
        actor: Some(caller.name()),
        data: serde_json::json!({ "id": id }),
    })
}
