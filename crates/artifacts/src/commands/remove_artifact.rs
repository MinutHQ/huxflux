use huxflux_files::stop_using;
use huxflux_kernel::{ArtifactId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};
use serde_json::json;

use crate::{artifacts_queries::find, artifacts_store, commands::publish_artifact::user_of};

/// With all versions and comments. Its files go a day later, if nothing else uses them.
pub fn remove_artifact(tx: &mut Tx<'_>, caller: Caller, id: ArtifactId) -> Result<()> {
    caller.require_user()?;
    let artifact = find(tx.connection(), caller, id)?;
    for version in artifacts_store::versions(tx.connection(), id)? {
        stop_using(tx, &user_of(id, version.number))?;
    }
    artifacts_store::remove(tx.connection(), id)?;
    tx.publish(NewEvent {
        topic: format!("artifact:{id}"),
        kind: "artifact.removed",
        actor: Some(caller.name()),
        data: json!({ "id": id, "agent": artifact.agent }),
    })
}
