use huxflux_kernel::{PullId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};
use serde_json::Value;

use crate::{
    pulls_model::{Wanted, pull_not_found},
    pulls_schedule::SECOND_MS,
    pulls_store,
};

/// Several apps can show the same pull request.
const JUST_READ_MS: i64 = 5 * SECOND_MS;

/// Reads it before everything else, unless that was just done. For when the user opens it.
pub fn refresh_pull(tx: &mut Tx<'_>, caller: Caller, id: PullId) -> Result<()> {
    caller.require_user()?;
    let mut pull = pulls_store::pull(tx.connection(), id)?.ok_or_else(pull_not_found)?;
    let now_ms = tx.now().as_millisecond();
    let was_just_read = pull.read_at_ms.is_some_and(|read| now_ms - read < JUST_READ_MS);
    if was_just_read || pull.wanted == Wanted::ByUser {
        return Ok(());
    }
    pull.wanted = Wanted::ByUser;
    pulls_store::save_pull(tx.connection(), &pull)?;
    tx.publish(NewEvent {
        topic: format!("pull:{id}"),
        kind: "pull.asked",
        actor: Some(caller.name()),
        data: Value::Null,
    })
}
