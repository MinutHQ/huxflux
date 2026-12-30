use huxflux_kernel::Result;
use huxflux_policy::{Caller, Scope};
use huxflux_store::{NewEvent, Tx};
use serde_json::json;

use crate::{notifications_notice::Topic, notifications_store};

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
    tx.publish(NewEvent {
        topic: "notifications".into(),
        kind: "notifications.changed",
        actor: Some(caller.name()),
        data: json!({ "scope": scope, "kind": kind, "wanted": wanted }),
    })
}
