use huxflux_artifacts::{Copied, artifact, keep_copy};
use huxflux_kernel::{ArtifactId, Result, ServerId};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    exchange_model::{Link, server_not_found},
    exchange_store as store,
};

/// A version that its home sent.
pub(crate) struct Fetched {
    pub(crate) server: ServerId,
    pub(crate) remote: String,
    pub(crate) version: String,
    /// The version that was known when it was asked for.
    pub(crate) instead_of: Option<String>,
}

/// Forgets the link if the user has deleted the artifact here since.
pub(crate) fn living_link(tx: &mut Tx<'_>, server: ServerId, remote: &str) -> Result<Option<Link>> {
    let Some(link) = store::link_to(tx.connection(), server, remote)? else { return Ok(None) };
    match artifact(tx.connection(), Caller::User, link.artifact) {
        Ok(_) => Ok(Some(link)),
        Err(error) if error.code() == "artifact_not_found" => {
            store::remove_link(tx.connection(), link.artifact)?;
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// Keeps it together with where it is from. Does nothing if something else happened while it was on its way.
pub(crate) fn keep_version(tx: &mut Tx<'_>, fetched: Fetched, copied: Copied) -> Result<Option<ArtifactId>> {
    let Fetched { server, remote, version, instead_of } = fetched;
    // The user may have disconnected it since.
    store::server(tx.connection(), server)?.ok_or_else(server_not_found)?;
    let known = living_link(tx, server, &remote)?;
    if known.as_ref().map(|link| &link.synced) != instead_of.as_ref() {
        return Ok(known.map(|link| link.artifact));
    }
    let artifact = keep_copy(tx, copied)?.id;
    store::save_link(tx.connection(), &Link { artifact, server, remote, synced: version })?;
    Ok(Some(artifact))
}
