//! The artifacts of this hub in the form of the protocol.

use huxflux_access::KeyReach;
use huxflux_agents::agent;
use huxflux_commonartifacts::{
    Access, Agent, ArtifactInfo, By, CommentInfo, Limits, Manifest, Obstacle, Page, VersionInfo, VisibleTo,
    check_files, person_here,
};
use huxflux_files::{Who, file_for, find_missing, uses_of};
use huxflux_kernel::{ArtifactId, Error, ErrorKind, FileHash, Result};
use huxflux_store::Tx;
use rusqlite::Connection;

use crate::{
    artifacts_model::{
        Artifact, Comment, MAX_FILES, Published, Version, artifact_not_found, version_not_found,
    },
    artifacts_queries::{manifest, settings},
    artifacts_records_queries::when,
    artifacts_sharing_store,
    artifacts_store::{self, Key, key_reused},
    artifacts_versions_store,
    artifacts_visitor::{Visitor, user_here},
    commands::{publish_artifact::artifact_in, receive_version::unchanged},
};

/// The space of everything that is in no project.
pub const NO_PROJECT: &str = "general";
const LISTED: usize = 50;

/// What this hub accepts from other systems.
pub fn limits(connection: &Connection) -> Result<Limits> {
    let bytes = u64::from(settings(connection)?.max_mb) << 20;
    let files = u32::try_from(MAX_FILES).unwrap_or(u32::MAX);
    Ok(Limits { file_bytes: bytes, version_bytes: bytes, files, ..Limits::default() })
}

pub(crate) fn obstacle(
    connection: &Connection,
    visitor: &Visitor,
    manifest: &Manifest,
    json: &str,
) -> Result<Option<Obstacle>> {
    if let Err(obstacle) = limits(connection)?.check(manifest, json) {
        return Ok(Some(obstacle));
    }
    let size_of = |hash: &str| {
        let hash: FileHash = hash.parse().map_err(Error::internal)?;
        let who = if reads_file(connection, visitor, hash)? { Who::User } else { visitor.who() };
        Ok::<_, Error>(file_for(connection, who, hash)?.map(|file| file.size))
    };
    Ok(check_files(manifest, size_of)?.err())
}

/// Whether the file is in something that an agent or another system may read.
fn reads_file(connection: &Connection, visitor: &Visitor, hash: FileHash) -> Result<bool> {
    if visitor.who() == Who::User {
        return Ok(false);
    }
    for user in uses_of(connection, hash)? {
        let Some(artifact) = artifact_in(&user) else { continue };
        match check_shared_file(connection, visitor, artifact, hash) {
            Ok(()) => return Ok(true),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(false)
}

/// Which of these they have to send. Agents and other systems hear nothing about what only the user
/// has sent.
pub fn missing_files(tx: &mut Tx<'_>, visitor: &Visitor, hashes: &[FileHash]) -> Result<Vec<FileHash>> {
    let mut missing = Vec::new();
    for hash in find_missing(tx, visitor.who(), hashes)? {
        if !reads_file(tx.connection(), visitor, hash)? {
            missing.push(hash);
        }
    }
    Ok(missing)
}

/// The ID of the current version.
pub(crate) fn newest(connection: &Connection, artifact: &Artifact) -> Result<String> {
    let found = artifacts_store::manifest(connection, artifact.id, artifact.version)?;
    Ok(found.ok_or_else(version_not_found)?.0)
}

/// What an earlier request with this key has made. It has to be the same request, for something they can see.
pub(crate) fn with_key(connection: &Connection, visitor: &Visitor, key: &Key) -> Result<Option<Published>> {
    let hidden =
        |error: Error| if error.code() == artifact_not_found().code() { key_reused() } else { error };
    if let Some((artifact, was_for)) = artifacts_store::with_key(connection, &key.key)? {
        if was_for != key.is_for {
            return Err(key_reused());
        }
        return visitor.find(connection, artifact.id).map(|_| Some(unchanged(&artifact))).map_err(hidden);
    }
    match artifacts_sharing_store::deleted_with_key(connection, &key.key)? {
        Some(id) => visitor.find(connection, id).map(|_| None).map_err(hidden),
        None => Ok(None),
    }
}

/// The most recently changed first.
pub fn shared(
    connection: &Connection,
    visitor: &Visitor,
    space: Option<&str>,
    cursor: Option<&str>,
) -> Result<Page<ArtifactInfo>> {
    let wrong = || Error::invalid("invalid_cursor", "This isn't from an earlier answer.");
    let before = match cursor {
        Some(cursor) => {
            let (at, number) = cursor.split_once('.').ok_or_else(wrong)?;
            Some((at.parse().map_err(|_| wrong())?, number.parse().map_err(|_| wrong())?))
        }
        None => None,
    };
    let key = visitor.key(connection)?;
    // Not left out afterwards, because a page with gaps would tell about them.
    let (project, only) = match key.as_ref().map(|key| &key.reach) {
        Some(KeyReach::Project { project }) => (Some(project.to_string()), None),
        Some(KeyReach::Artifacts { artifacts }) => (None, Some(serde_json::to_string(artifacts)?)),
        Some(KeyReach::Everything) | None => (None, None),
    };
    let place = (space.or(project.as_deref()), only.as_deref());
    let found = artifacts_store::shared(connection, visitor, place, before, LISTED)?;
    let last = found.last().filter(|_| found.len() == LISTED);
    let next = last.map(|last| format!("{}.{}", last.updated_at_ms, last.number));
    let mut items = Vec::with_capacity(found.len());
    for artifact in found {
        let (person, agents) = visitor.both(key.as_ref(), &artifact);
        let rights = if visitor.is_agent() { agents } else { person };
        if !rights.is_empty() {
            items.push(described(connection, visitor, &artifact)?);
        }
    }
    Ok(Page { items, next, after: None })
}

pub fn shared_artifact(connection: &Connection, visitor: &Visitor, id: ArtifactId) -> Result<ArtifactInfo> {
    described(connection, visitor, &visitor.find(connection, id)?.0)
}

fn described(connection: &Connection, visitor: &Visitor, artifact: &Artifact) -> Result<ArtifactInfo> {
    let id = artifact.id;
    let versions = artifacts_store::versions(connection, id)?;
    let current = versions.iter().find(|version| version.number == artifact.version);
    let current = current.ok_or_else(version_not_found)?;
    let key = visitor.key(connection)?;
    let (can, agents) = visitor.both(key.as_ref(), artifact);
    let access = Access { can, agents, visible_to: VisibleTo::Private };
    // A key for single artifacts doesn't tell about projects.
    let has_space = key.is_none_or(|key| key.reaches_project(artifact.project));
    let space = artifact.project.map_or_else(|| NO_PROJECT.into(), |project| project.to_string());
    let user = user_here(connection, id)?;
    Ok(ArtifactInfo {
        id: id.to_string(),
        space: has_space.then_some(space),
        title: artifact.title.clone(),
        kind: artifact.kind.clone(),
        current: current.hash.clone(),
        updated_at: when(artifact.updated_at_ms),
        access,
        updated_by: Some(by(connection, id, current)?),
        me: Some(user.id.clone()),
        owner: Some(user),
        url: None,
        more: serde_json::Map::new(),
    })
}

fn by(connection: &Connection, id: ArtifactId, version: &Version) -> Result<By> {
    if let Some(by) = &version.by {
        return Ok(by.clone());
    }
    let maker = match version.made_by {
        Some(maker) => {
            let here = person_here(
                &artifacts_sharing_store::secret(connection)?,
                &id.to_string(),
                &maker.to_string(),
            );
            Some(Agent { id: Some(here), name: agent(connection, maker)?.name, ..Agent::default() })
        }
        None => None,
    };
    Ok(By { person: Some(user_here(connection, id)?), agent: maker })
}

pub(crate) fn author_of(connection: &Connection, id: ArtifactId, number: u32) -> Result<By> {
    let versions = artifacts_store::versions(connection, id)?;
    let version = versions.iter().find(|version| version.number == number);
    by(connection, id, version.ok_or_else(version_not_found)?)
}

/// The newest first.
pub fn history(connection: &Connection, visitor: &Visitor, id: ArtifactId) -> Result<Vec<VersionInfo>> {
    visitor.find(connection, id)?;
    let versions = artifacts_store::versions(connection, id)?;
    let mut entries = Vec::with_capacity(versions.len());
    let mut before = None;
    for version in versions {
        entries.push(VersionInfo {
            id: version.hash.clone(),
            based_on: before.replace(version.hash.clone()),
            by: Some(by(connection, id, &version)?),
            created_at: when(version.created_at_ms),
            deleted: version.deleted,
        });
    }
    entries.reverse();
    Ok(entries)
}

/// The exact bytes of a manifest.
pub fn shared_version(
    connection: &Connection,
    visitor: &Visitor,
    id: ArtifactId,
    hash: &str,
) -> Result<String> {
    visitor.find(connection, id)?;
    if artifacts_versions_store::is_deleted(connection, id, hash)? {
        return Err(Error::not_found("version_deleted", "This version was deleted."));
    }
    let number = artifacts_store::number_of(connection, id, hash)?.ok_or_else(version_not_found)?;
    Ok(manifest(connection, id, number)?.1.json)
}

/// Fails unless a version of this artifact has the file.
pub fn check_shared_file(
    connection: &Connection,
    visitor: &Visitor,
    id: ArtifactId,
    hash: FileHash,
) -> Result<()> {
    visitor.find(connection, id)?;
    for number in artifacts_store::naming(connection, id, &hash.to_string())? {
        let (manifest, _) = manifest(connection, id, number)?;
        if manifest.files.iter().any(|file| file.sha256 == hash.to_string()) {
            return Ok(());
        }
    }
    Err(Error::not_found("file_missing", "The artifact has no such file."))
}

/// The oldest first.
pub fn shared_comments(
    connection: &Connection,
    visitor: &Visitor,
    id: ArtifactId,
) -> Result<Vec<CommentInfo>> {
    visitor.find(connection, id)?;
    let all = artifacts_store::comments(connection, id)?;
    all.into_iter().map(|comment| comment_info(connection, id, comment)).collect()
}

pub(crate) fn comment_info(connection: &Connection, id: ArtifactId, comment: Comment) -> Result<CommentInfo> {
    let by = match comment.by {
        Some(by) => by,
        None => By { person: Some(user_here(connection, id)?), agent: None },
    };
    let versions = artifacts_store::versions(connection, id)?;
    let version = versions.into_iter().find(|version| version.number == comment.version);
    Ok(CommentInfo {
        id: comment.id.to_string(),
        version: version.map(|version| version.hash).unwrap_or_default(),
        text: comment.text,
        place: comment.place.map(serde_json::to_value).transpose()?,
        by,
        created_at: when(comment.created_at_ms),
        edited_at: comment.edited_at_ms.map(when),
        resolved: comment.resolved,
    })
}
