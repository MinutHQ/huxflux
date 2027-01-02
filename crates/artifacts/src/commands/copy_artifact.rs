use huxflux_files::Who;
use huxflux_kernel::{ArtifactId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    artifacts_model::{Artifact, Origin, Published},
    artifacts_protocol::author_of,
    artifacts_queries::{find, manifest},
    commands::{
        publish_artifact::{Author, Fresh},
        receive_version::{fresh, keep},
    },
};

/// The newest version as an artifact of its own, whose home is this hub. Agents only get it if every home that it
/// came from allows that.
pub fn copy_artifact(tx: &mut Tx<'_>, caller: Caller, id: ArtifactId) -> Result<Published> {
    caller.require_user()?;
    let old = find(tx.connection(), caller, id)?;
    let (manifest, sealed) = manifest(tx.connection(), id, old.version)?;
    let by = author_of(tx.connection(), id, old.version)?;
    let is_from_elsewhere = old.origin == Origin::Elsewhere;
    let home_agents = old.home_agents.or_else(|| is_from_elsewhere.then(Default::default));
    let new = Artifact { project: old.project, home_agents, ..fresh(&manifest, Origin::Received) };
    keep(tx, new, Fresh { manifest, sealed, author: Author::Elsewhere(by) }, None, Who::User)
}
