use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    decisions_asking::publish,
    decisions_decider::Deciders,
    decisions_model::{NewConnection, check_connection},
    decisions_store,
};

/// There is one at a time. From now on, it gets the text of whatever is to be decided.
pub fn connect_decider(
    tx: &mut Tx<'_>,
    caller: Caller,
    deciders: &Deciders,
    new: NewConnection,
) -> Result<()> {
    caller.require_user()?;
    let info = deciders.find(&new.decider)?.describe();
    let before = decisions_store::connection(tx.connection())?;
    let saved = check_connection(info, new, before.as_ref())?;
    decisions_store::save(tx.connection(), &saved)?;
    publish(tx, Some(caller), Some(saved))
}
