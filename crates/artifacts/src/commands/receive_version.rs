use huxflux_commonartifacts::{Manifest, Obstacle, Right, Rights, Sealed};
use huxflux_files::{Who, file_for, use_file};
use huxflux_kernel::{ArtifactId, Error, ProjectId, Result};
use huxflux_store::Tx;

use crate::{
    artifacts_model::{Artifact, MAX_VERSIONS, Origin, Published, clean_title, invalid},
    artifacts_protocol::{NO_PROJECT, newest, obstacle, with_key},
    artifacts_store::Key,
    artifacts_versions_store,
    artifacts_visitor::Visitor,
    commands::publish_artifact::{Author, Fresh, save, user_of},
};

/// A version that another system sends. This hub becomes its home.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Incoming {
    pub target: Target,
    /// The exact bytes.
    pub manifest: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    New {
        project: Option<ProjectId>,
        /// The same one again gives the same artifact.
        key: String,
    },
    /// The next version of this one.
    Next { artifact: ArtifactId, based_on: Option<String> },
}

/// The inner error is something that the sender can put right, such as missing files. Nothing is saved then.
pub fn receive_version(
    tx: &mut Tx<'_>,
    visitor: &Visitor,
    new: &Incoming,
) -> Result<Result<Published, Obstacle>> {
    let (manifest, sealed) = received(&new.manifest)?;
    let (artifact, key) = match &new.target {
        Target::New { project, key } => {
            visitor.check_new(tx.connection(), *project)?;
            let space = project.map_or_else(|| NO_PROJECT.into(), |project| project.to_string());
            let key = Key { key: key.clone(), is_for: format!("{space} {}", sealed.id) };
            if let Some(known) = with_key(tx.connection(), visitor, &key)? {
                return Ok(Ok(known));
            }
            let pushed_by = visitor.system;
            let artifact = Artifact { project: *project, pushed_by, ..fresh(&manifest, Origin::Received) };
            (artifact, Some(key))
        }
        Target::Next { artifact, based_on } => {
            let (artifact, allowed) = visitor.find(tx.connection(), *artifact)?;
            allowed.needs(Right::Write)?;
            let current = newest(tx.connection(), &artifact)?;
            // If several of these fit, their order is part of the protocol.
            check_not_deleted(tx, artifact.id, &sealed.id)?;
            if current == sealed.id {
                return Ok(Ok(unchanged(&artifact)));
            }
            if based_on.as_deref() != Some(current.as_str()) {
                let text = "Someone has published another version. Get it first.";
                return Err(Error::conflict("artifact_changed", text));
            }
            (artifact, None)
        }
    };
    if let Some(obstacle) = obstacle(tx.connection(), visitor, &manifest, &sealed.json)? {
        return Ok(Err(obstacle));
    }
    let author = Author::Elsewhere(visitor.by(tx.connection(), artifact.id)?);
    keep(tx, artifact, Fresh { manifest, sealed, author }, key.as_ref(), visitor.who()).map(Ok)
}

pub(crate) fn received(json: &str) -> Result<(Manifest, Sealed)> {
    Manifest::receive(json).map_err(|problem| invalid(problem.to_string()))
}

pub(crate) fn unchanged(artifact: &Artifact) -> Published {
    Published { id: artifact.id, number: artifact.number, version: artifact.version, is_new: false }
}

pub(crate) fn check_not_deleted(tx: &Tx<'_>, id: ArtifactId, hash: &str) -> Result<()> {
    if artifacts_versions_store::is_deleted(tx.connection(), id, hash)? {
        return Err(Error::not_found("version_deleted", "This version was deleted."));
    }
    Ok(())
}

/// One that no agent of this hub made.
pub(crate) fn fresh(manifest: &Manifest, origin: Origin) -> Artifact {
    Artifact {
        id: ArtifactId::generate(),
        number: 0,
        kind: manifest.kind.clone(),
        title: clean_title(&manifest.title),
        agent: None,
        project: None,
        origin,
        agents: Rights::default(),
        pushed_by: None,
        home_agents: None,
        version: 0,
        created_at_ms: 0,
        updated_at_ms: 0,
    }
}

/// Saves what came from elsewhere, as a new artifact if it has no number yet. Its files have to be here already.
pub(crate) fn keep(
    tx: &mut Tx<'_>,
    artifact: Artifact,
    new: Fresh,
    key: Option<&Key>,
    sender: Who,
) -> Result<Published> {
    if artifacts_versions_store::count_published(tx.connection(), artifact.id)? >= MAX_VERSIONS {
        let text = format!("It has {MAX_VERSIONS} versions already.");
        return Err(Error::conflict("too_many_artifacts", text));
    }
    let user = user_of(artifact.id, artifacts_versions_store::next_number(tx.connection(), artifact.id)?);
    for file in &new.manifest.files {
        let hash = file.sha256.parse().map_err(Error::internal)?;
        // Now it is the user's too.
        let owner = file_for(tx.connection(), Who::User, hash)?.map_or(sender, |_| Who::User);
        if use_file(tx, owner, hash, &[Who::User], &user)?.size != file.size {
            return Err(invalid(format!("{} has another size.", file.path)));
        }
    }
    let saved = save(tx, artifact, new, key)?;
    Ok(Published { is_new: true, ..unchanged(&saved) })
}
