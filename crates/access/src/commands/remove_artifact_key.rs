use huxflux_kernel::{ArtifactKeyId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{access_artifact_keys_store as store, commands::change_artifact_key::key_not_found};

pub(crate) const ARTIFACT_KEY_REMOVED: &str = "artifact_key.removed";

/// It stops working at once, also for requests that are still open.
pub fn remove_artifact_key(tx: &mut Tx<'_>, caller: Caller, id: ArtifactKeyId) -> Result<()> {
    caller.require_user()?;
    if !store::remove(tx.connection(), id)? {
        return Err(key_not_found());
    }
    tx.publish(NewEvent {
        topic: format!("artifact-key:{id}"),
        kind: ARTIFACT_KEY_REMOVED,
        actor: Some(caller.name()),
        data: serde_json::json!({}),
    })
}
