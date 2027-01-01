use huxflux_kernel::{ConnectRequestId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{access_connect_queries::waiting, access_connect_store, access_events::AccessEvent};

pub fn decline_connect(tx: &mut Tx<'_>, caller: Caller, id: ConnectRequestId) -> Result<()> {
    caller.require_user()?;
    waiting(tx.connection(), id, tx.now().as_millisecond())?;
    access_connect_store::decline(tx.connection(), id)?;
    announce_end(tx, id)
}

/// It doesn't wait for the user any more.
pub(crate) fn announce_end(tx: &mut Tx<'_>, id: ConnectRequestId) -> Result<()> {
    tx.publish(NewEvent::new(format!("connect-request:{id}"), None, &AccessEvent::ConnectEnded {})?)
}
