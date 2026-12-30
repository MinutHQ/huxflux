use huxflux_kernel::{Result, TrackerId};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    trackers_answers::publish,
    trackers_model::{NewConnection, check_connection},
    trackers_store,
    trackers_tracker::Trackers,
};

pub fn connect_tracker(
    tx: &mut Tx<'_>,
    caller: Caller,
    trackers: &Trackers,
    new: NewConnection,
) -> Result<TrackerId> {
    caller.require_user()?;
    let info = trackers.find(&new.tracker)?.describe();
    let saved = check_connection(info, new)?;
    trackers_store::save_connection(tx.connection(), &saved)?;
    let id = saved.id;
    publish(tx, Some(caller), saved)?;
    Ok(id)
}
