use huxflux_kernel::Result;
use huxflux_policy::{Caller, Scope};
use huxflux_store::{NewEvent, Tx};

use crate::{notifications_events::NotificationEvent, notifications_notice::Topic, notifications_store};

/// `None` goes back to the next wider choice. It counts for what happens from now on.
pub fn choose(
    tx: &mut Tx<'_>,
    caller: Caller,
    scope: Scope,
    kind: Option<Topic>,
    wanted: Option<bool>,
) -> Result<()> {
    caller.require_user()?;
    notifications_store::save_choice(tx.connection(), &scope.to_string(), kind, wanted)?;
    tx.publish(NewEvent::new("notifications", Some(caller.name()), &NotificationEvent::Changed {})?)
}
