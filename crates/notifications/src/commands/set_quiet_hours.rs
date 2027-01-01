use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{notifications_events::NotificationEvent, notifications_quiet::QuietHours, notifications_store};

pub fn set_quiet_hours(tx: &mut Tx<'_>, caller: Caller, hours: Option<&QuietHours>) -> Result<()> {
    caller.require_user()?;
    hours.map(QuietHours::check).transpose()?;
    notifications_store::save_quiet_hours(tx.connection(), hours)?;
    notifications_store::plan_again(tx.connection(), tx.now().as_millisecond())?;
    tx.publish(NewEvent::new("notifications", Some(caller.name()), &NotificationEvent::Changed {})?)
}
