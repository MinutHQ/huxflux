use huxflux_commonartifacts::Right;
use huxflux_files::stop_using;
use huxflux_kernel::{ArtifactId, Error, Result};
use huxflux_store::{NewEvent, Tx};
use serde_json::json;

use crate::{
    artifacts_model::version_not_found, artifacts_protocol::newest, artifacts_store,
    artifacts_visitor::Visitor, commands::publish_artifact::user_of,
};

/// For something that should never have been there, such as a password. Its place in the history stays.
pub fn delete_version(tx: &mut Tx<'_>, visitor: &Visitor, id: ArtifactId, hash: &str) -> Result<()> {
    let (artifact, allowed) = visitor.find(tx.connection(), id)?;
    allowed.needs(Right::Write)?;
    let mut versions = artifacts_store::versions(tx.connection(), id)?;
    versions.retain(|version| version.hash == hash);
    if versions.is_empty() {
        return Err(version_not_found());
    }
    if newest(tx.connection(), &artifact)? == hash {
        let text = "This is the current version. Publish another one first.";
        return Err(Error::conflict("version_in_use", text));
    }
    if versions.iter().all(|version| version.deleted) {
        return Ok(());
    }
    for version in &versions {
        stop_using(tx, &user_of(id, version.number))?;
    }
    artifacts_store::delete_version(tx.connection(), id, hash)?;
    tx.publish(NewEvent {
        topic: format!("artifact:{id}"),
        kind: "artifact.version_deleted",
        actor: None,
        data: json!({ "id": id, "hash": hash }),
    })
}
