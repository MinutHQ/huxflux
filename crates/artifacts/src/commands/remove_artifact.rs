use huxflux_commonartifacts::Right;
use huxflux_files::stop_using;
use huxflux_kernel::{ArtifactId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    artifacts_events::ArtifactEvent, artifacts_model::Artifact, artifacts_queries::find,
    artifacts_sharing_store, artifacts_store, artifacts_visitor::Visitor, artifacts_worker::offer_data_tool,
    commands::publish_artifact::user_of,
};

/// With all versions and comments. Its files go a day later, if nothing else uses them.
pub fn remove_artifact(tx: &mut Tx<'_>, caller: Caller, id: ArtifactId) -> Result<()> {
    caller.require_user()?;
    let artifact = find(tx.connection(), caller, id)?;
    remove(tx, caller, &artifact, false)
}

/// For whoever asks from another system. Doing it again is a success.
pub fn remove_shared(tx: &mut Tx<'_>, visitor: &Visitor, id: ArtifactId) -> Result<()> {
    let (artifact, allowed) = match visitor.find(tx.connection(), id) {
        Ok(found) => found,
        Err(error) if error.code() == "artifact_deleted" => return Ok(()),
        Err(error) => return Err(error),
    };
    allowed.needs(Right::Write)?;
    remove(tx, Caller::User, &artifact, visitor.is_agent())
}

pub(crate) fn remove(tx: &mut Tx<'_>, caller: Caller, artifact: &Artifact, by_agent: bool) -> Result<()> {
    let id = artifact.id;
    let versions = artifacts_store::versions(tx.connection(), id)?;
    for version in &versions {
        stop_using(tx, &user_of(id, version.number))?;
    }
    let first = versions.iter().min_by_key(|version| version.number).and_then(|first| first.by.as_ref());
    let agents = by_agent || first.is_some_and(|by| by.agent.is_some());
    artifacts_sharing_store::remove(tx.connection(), id, agents, tx.now().as_millisecond())?;
    offer_data_tool(tx)?;
    tx.publish(NewEvent::new(
        format!("artifact:{id}"),
        Some(caller.name()),
        &ArtifactEvent::Removed { id, agent: artifact.agent },
    )?)
}
