use huxflux_commonartifacts::{Audience, Right};
use huxflux_files::stop_using;
use huxflux_kernel::{ArtifactId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};
use serde_json::json;

use crate::{
    artifacts_access::rights, artifacts_model::Artifact, artifacts_queries::find, artifacts_sharing_store,
    artifacts_store, artifacts_visitor::Visitor, commands::publish_artifact::user_of,
};

/// With all versions and comments. Its files go a day later, if nothing else uses them.
pub fn remove_artifact(tx: &mut Tx<'_>, caller: Caller, id: ArtifactId) -> Result<()> {
    caller.require_user()?;
    let artifact = find(tx.connection(), caller, id)?;
    remove(tx, caller, &artifact)
}

/// For whoever asks from another system. Doing it again is a success.
pub fn remove_shared(tx: &mut Tx<'_>, visitor: &Visitor, id: ArtifactId) -> Result<()> {
    let (artifact, allowed) = match visitor.find(tx.connection(), id) {
        Ok(found) => found,
        Err(error) if error.code() == "artifact_deleted" => return Ok(()),
        Err(error) => return Err(error),
    };
    allowed.needs(Right::Write)?;
    remove(tx, Caller::User, &artifact)
}

pub(crate) fn remove(tx: &mut Tx<'_>, caller: Caller, artifact: &Artifact) -> Result<()> {
    let id = artifact.id;
    for version in artifacts_store::versions(tx.connection(), id)? {
        stop_using(tx, &user_of(id, version.number))?;
    }
    let agents = rights(Audience::Agent, artifact).has(Right::Read);
    artifacts_sharing_store::remove(tx.connection(), id, agents, tx.now().as_millisecond())?;
    tx.publish(NewEvent {
        topic: format!("artifact:{id}"),
        kind: "artifact.removed",
        actor: Some(caller.name()),
        data: json!({ "id": id, "agent": artifact.agent }),
    })
}
