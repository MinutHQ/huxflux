use huxflux_agents::{agent, agents_of};
use huxflux_commonartifacts::{Manifest, Sealed};
use huxflux_kernel::{AgentId, ArtifactId, Error, ProjectId, Result};
use huxflux_policy::Caller;
use huxflux_tools::is_on;
use rusqlite::Connection;

use crate::{
    artifacts_access::sees,
    artifacts_kinds::{Shown, kind_named},
    artifacts_model::{
        Artifact, ArtifactDetails, ArtifactSettings, DEFAULT_MAX_MB, artifact_not_found, version_not_found,
    },
    artifacts_store,
    artifacts_tools::TOOL_NAMES,
};

/// Which artifacts to list. By default, all.
#[derive(Clone, Copy, Debug, Default)]
pub struct Filter {
    pub agent: Option<AgentId>,
    pub project: Option<ProjectId>,
    /// Only those with a smaller number.
    pub before: Option<u32>,
    pub limit: u32,
}

/// An artifact of which an agent made a version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    pub artifact: Artifact,
    /// The newest one that is by this agent.
    pub version: u32,
}

/// The newest first.
pub fn artifacts(connection: &Connection, caller: Caller, filter: Filter) -> Result<Vec<Artifact>> {
    let Filter { agent, project, before, limit } = filter;
    match caller {
        Caller::User => artifacts_store::artifacts(connection, agent, project, false, before, limit),
        Caller::Agent(own) => {
            artifacts_store::artifacts(connection, Some(own.agent), own.project, true, before, limit)
        }
        Caller::Outside(id) => {
            let mut found = Vec::new();
            for own in
                agents_of(connection, id)?.into_iter().filter(|own| agent.is_none_or(|one| one == *own))
            {
                found.extend(artifacts_store::artifacts(
                    connection,
                    Some(own),
                    project,
                    false,
                    before,
                    limit,
                )?);
            }
            found.sort_by_key(|artifact| std::cmp::Reverse(artifact.number));
            found.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
            Ok(found)
        }
    }
}

/// Only if this one may see it. An outside agent sees what was made for it.
fn visible(connection: &Connection, caller: Caller, found: Option<Artifact>) -> Result<Artifact> {
    let artifact = found.ok_or_else(artifact_not_found)?;
    let is_visible = match caller {
        Caller::Outside(id) => agent(connection, artifact.agent)?.connection == Some(id),
        _ => sees(caller, &artifact),
    };
    if is_visible { Ok(artifact) } else { Err(artifact_not_found()) }
}

pub fn artifact(connection: &Connection, caller: Caller, id: ArtifactId) -> Result<ArtifactDetails> {
    let artifact = find(connection, caller, id)?;
    let versions = artifacts_store::versions(connection, id)?;
    // Agents get them in a message, once the user has finished.
    let comments =
        if caller == Caller::User { artifacts_store::comments(connection, id)? } else { Vec::new() };
    Ok(ArtifactDetails { artifact, versions, comments })
}

pub fn artifact_with_number(connection: &Connection, caller: Caller, number: u32) -> Result<Artifact> {
    let found = artifacts_store::artifact_with_number(connection, number)?;
    visible(connection, caller, found)
}

pub(crate) fn find(connection: &Connection, caller: Caller, id: ArtifactId) -> Result<Artifact> {
    let found = artifacts_store::artifact(connection, id)?;
    visible(connection, caller, found)
}

/// What a version consists of, with the exact bytes that its hash is of. The caller has checked who asks.
pub fn manifest(connection: &Connection, id: ArtifactId, version: u32) -> Result<(Manifest, Sealed)> {
    let found = artifacts_store::manifest(connection, id, version)?;
    let (hash, json) = found.ok_or_else(version_not_found)?;
    let manifest = Manifest::open(&hash, &json).map_err(Error::internal)?;
    Ok((manifest, Sealed { id: hash, json }))
}

/// Every artifact that this agent made or changed since then.
pub fn made_since(connection: &Connection, agent: AgentId, since_ms: i64) -> Result<Vec<Made>> {
    let made = artifacts_store::made_since(connection, agent, since_ms)?;
    Ok(made.into_iter().map(|(artifact, version)| Made { artifact, version }).collect())
}

/// A version that needs a frame. The newest one if none is named.
pub(crate) fn page(
    connection: &Connection,
    caller: Caller,
    id: ArtifactId,
    version: Option<u32>,
) -> Result<(u32, Manifest)> {
    let artifact = find(connection, caller, id)?;
    let version = version.unwrap_or(artifact.version);
    let (manifest, _) = manifest(connection, id, version)?;
    if kind_named(&manifest.kind)?.shown != Shown::InFrame {
        let text = "Only web pages need this. Show or download the files of this one.";
        return Err(Error::conflict("not_a_page", text));
    }
    Ok((version, manifest))
}

pub fn settings(connection: &Connection) -> Result<ArtifactSettings> {
    let saved = artifacts_store::settings(connection)?;
    let (max_mb, hidden) = saved.unwrap_or((DEFAULT_MAX_MB, Vec::new()));
    let mut tools = true;
    for name in TOOL_NAMES {
        tools &= is_on(connection, name)?;
    }
    Ok(ArtifactSettings { tools, max_mb, hidden })
}
