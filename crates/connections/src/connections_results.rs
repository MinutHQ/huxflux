//! What came out of a request: artifacts and pull requests.

use huxflux_artifacts::{Filter, artifact, artifacts, made_since, manifest_for};
use huxflux_files::Files;
use huxflux_kernel::{ArtifactId, ConnectionId, Error, Result};
use huxflux_policy::Caller;
use huxflux_projects::project;
use huxflux_pulls::pulls_of;
use rusqlite::Connection;

use crate::connections_model::Request;

/// More than this is a link to follow, not something to read into a conversation.
pub(crate) const MOST_BYTES: u64 = 512 * 1024;
const MOST_LISTED: u32 = 50;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Made {
    pub(crate) id: ArtifactId,
    pub(crate) number: u32,
    pub(crate) version: u32,
    pub(crate) title: String,
    pub(crate) kind: String,
    /// What it shows, for whoever can't see it.
    pub(crate) text: String,
    /// The path of the file to open.
    pub(crate) entry: String,
    pub(crate) files: Vec<MadeFile>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MadeFile {
    pub(crate) path: String,
    pub(crate) media_type: String,
    pub(crate) size: u64,
    hash: String,
}

/// What the agents of this request made since it began.
pub(crate) fn made_for(connection: &Connection, request: &Request) -> Result<Vec<Made>> {
    let caller = Caller::Outside(request.connection);
    let found: Vec<_> = if request.project.is_some() {
        let filter = Filter { project: request.project, limit: MOST_LISTED, ..Filter::default() };
        artifacts(connection, caller, filter)?.into_iter().map(|one| (one.id, one.version)).collect()
    } else {
        let made = made_since(connection, request.agent, request.created_at_ms)?.into_iter();
        made.map(|one| (one.artifact.id, one.version)).collect()
    };
    found.into_iter().map(|(id, version)| described(connection, caller, id, Some(version))).collect()
}

pub(crate) fn made_by(connection: &Connection, me: ConnectionId) -> Result<Vec<Made>> {
    let caller = Caller::Outside(me);
    let all = artifacts(connection, caller, Filter { limit: MOST_LISTED, ..Filter::default() })?.into_iter();
    all.map(|one| described(connection, caller, one.id, None)).collect()
}

pub(crate) fn described(
    connection: &Connection,
    caller: Caller,
    id: ArtifactId,
    version: Option<u32>,
) -> Result<Made> {
    let known = artifact(connection, caller, id)?.artifact;
    let version = version.unwrap_or(known.version);
    let (manifest, _) = manifest_for(connection, caller, id, version)?;
    let file = |file: huxflux_commonartifacts::PackedFile| MadeFile {
        path: file.path,
        media_type: file.media_type,
        size: file.size,
        hash: file.sha256,
    };
    Ok(Made {
        id,
        number: known.number,
        version,
        title: manifest.title,
        kind: manifest.kind,
        text: manifest.text,
        entry: manifest.entry,
        files: manifest.files.into_iter().map(file).collect(),
    })
}

impl Made {
    pub(crate) fn file(&self, path: Option<&str>) -> Result<&MadeFile> {
        let path = path.unwrap_or(&self.entry);
        let missing = || Error::not_found("file_missing", "This version has no such file.");
        self.files.iter().find(|file| file.path == path).ok_or_else(missing)
    }
}

impl MadeFile {
    /// Blocks for a moment. The start of the file, if it is larger than `MOST_BYTES`.
    pub(crate) fn content(&self, files: &Files) -> Result<Vec<u8>> {
        let broken = |_| Error::internal(std::io::Error::other("a manifest has a broken hash"));
        Ok(files.start_of(self.hash.parse().map_err(broken)?, MOST_BYTES)?)
    }
}

/// The addresses of the pull requests that its agents have opened.
pub(crate) fn pulls_for(connection: &Connection, request: &Request) -> Result<Vec<String>> {
    let agents = match request.project {
        Some(id) => project(connection, id)?.agents,
        None => vec![request.agent],
    };
    let mut found: Vec<String> = Vec::new();
    for agent in agents {
        let urls = pulls_of(connection, agent)?.into_iter().filter_map(|pull| Some(pull.summary?.url));
        found.extend(urls);
    }
    found.sort_unstable();
    found.dedup();
    Ok(found)
}
