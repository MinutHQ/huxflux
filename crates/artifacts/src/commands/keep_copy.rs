//! What this hub keeps of artifacts whose home is another server.

use huxflux_commonartifacts::{By, Rights};
use huxflux_files::{Who, stop_using};
use huxflux_kernel::{ArtifactId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    artifacts_events::ArtifactEvent,
    artifacts_model::{Artifact, Origin, Published, artifact_not_found, clean_title},
    artifacts_protocol::newest,
    artifacts_queries::manifest,
    artifacts_sharing_store, artifacts_store,
    artifacts_worker::offer_data_tool,
    commands::{
        publish_artifact::{Author, Fresh, user_of},
        receive_version::{check_not_deleted, fresh, keep, received, unchanged},
        remove_artifact::remove,
    },
};

/// A version as its home sent it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copied {
    /// Missing if there is no copy yet.
    pub artifact: Option<ArtifactId>,
    /// The exact bytes.
    pub manifest: String,
    pub by: By,
    /// What the home allows the user's agents.
    pub agents: Rights,
}

/// Its files have to be here already, saved for the user.
pub fn keep_copy(tx: &mut Tx<'_>, copied: Copied) -> Result<Published> {
    let Copied { artifact, manifest, by, agents } = copied;
    let (manifest, sealed) = received(&manifest)?;
    let known = artifact.map(|id| known(tx, id)).transpose()?;
    if let Some(known) = &known {
        // First, because the event for the new version tells who may see it.
        set_home_rights(tx, known.id, &agents)?;
        if newest(tx.connection(), known)? == sealed.id {
            return Ok(unchanged(known));
        }
        check_not_deleted(tx, known.id, &sealed.id)?;
    }
    let artifact = known.unwrap_or_else(|| fresh(&manifest, Origin::Elsewhere));
    keep(
        tx,
        Artifact { home_agents: Some(agents), ..artifact },
        Fresh { manifest, sealed, author: Author::Home(by) },
        None,
        Who::User,
    )
}

fn known(tx: &Tx<'_>, id: ArtifactId) -> Result<Artifact> {
    artifacts_store::artifact(tx.connection(), id)?.ok_or_else(artifact_not_found)
}

/// Counts from the next time an agent asks.
pub fn set_home_rights(tx: &mut Tx<'_>, id: ArtifactId, agents: &Rights) -> Result<()> {
    if known(tx, id)?.home_agents.as_ref() == Some(agents) {
        return Ok(());
    }
    artifacts_sharing_store::set_home_agents(tx.connection(), id, agents)?;
    tx.publish(NewEvent::new(
        format!("artifact:{id}"),
        None,
        &ArtifactEvent::AccessChanged { id, agents: None, home_agents: Some(agents.clone()) },
    )?)
}

/// Deletes what is only a copy of what another home has, such as when the user lost access there. What was made
/// here or for this hub stays. Says whether anything did.
pub fn drop_copy(tx: &mut Tx<'_>, id: ArtifactId) -> Result<bool> {
    let artifact = known(tx, id)?;
    let versions = artifacts_store::versions(tx.connection(), id)?;
    let (copied, own): (Vec<_>, Vec<_>) =
        versions.into_iter().filter(|version| !version.deleted).partition(|version| version.copied);
    let Some(last) = own.last() else {
        remove(tx, Caller::User, &artifact, false)?;
        return Ok(false);
    };
    artifacts_sharing_store::make_own(tx.connection(), id)?;
    for version in &copied {
        stop_using(tx, &user_of(id, version.number))?;
        artifacts_store::forget_version(tx.connection(), id, version.number)?;
    }
    if copied.iter().any(|version| version.number == artifact.version) {
        let (before, _) = manifest(tx.connection(), id, last.number)?;
        let artifact = Artifact {
            version: last.number,
            title: clean_title(&before.title),
            updated_at_ms: tx.now().as_millisecond(),
            ..artifact
        };
        artifacts_store::set_newest(tx.connection(), &artifact)?;
        offer_data_tool(tx)?;
    }
    tx.publish(NewEvent::new(format!("artifact:{id}"), None, &ArtifactEvent::CopyDropped { id })?)?;
    Ok(true)
}
