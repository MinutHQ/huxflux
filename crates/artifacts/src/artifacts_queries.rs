use huxflux_agents::{agent, agents_of};
use huxflux_commonartifacts::{Manifest, Sealed};
use huxflux_kernel::{AgentId, ArtifactId, Error, ProjectId, Result};
use huxflux_policy::{Caller, Subject};
use huxflux_tools::is_on;
use rusqlite::Connection;

use crate::{
    artifacts_access::Reach,
    artifacts_kinds::{Shown, kind_named},
    artifacts_model::{
        Artifact, ArtifactDetails, ArtifactSettings, DEFAULT_MAX_MB, artifact_not_found, clean_title,
        version_not_found,
    },
    artifacts_sharing_store, artifacts_store,
    artifacts_tools::TOOL_NAMES,
    commands::give_artifact::{Gift, GivenTo, Receiver},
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
    let found = match caller {
        Caller::User => return artifacts_store::artifacts(connection, agent, project, before, limit),
        Caller::Agent(own) => artifacts_store::within_reach(connection, own, before, limit)?,
        Caller::Outside(id) => {
            let mut found = Vec::new();
            for own in
                agents_of(connection, id)?.into_iter().filter(|own| agent.is_none_or(|one| one == *own))
            {
                found.extend(artifacts_store::artifacts(connection, Some(own), project, before, limit)?);
            }
            found.sort_by_key(|artifact| std::cmp::Reverse(artifact.number));
            found.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
            found
        }
    };
    let mut visible = Vec::with_capacity(found.len());
    for artifact in found {
        let reach = reach_of(connection, caller, &artifact)?;
        visible.extend(as_seen(connection, reach, artifact)?);
    }
    Ok(visible)
}

/// How far an agent gets with it. One that works for another system never gets what the user can see elsewhere.
pub(crate) fn reach(connection: &Connection, subject: Subject, artifact: &Artifact) -> Result<Reach> {
    let given = artifacts_sharing_store::given(connection, artifact.id, subject)?;
    let works_for_others = given.is_some() && agent(connection, subject.agent)?.connection.is_some();
    Ok(Reach::of(subject, artifact, given.filter(|_| !works_for_others)))
}

fn reach_of(connection: &Connection, caller: Caller, artifact: &Artifact) -> Result<Reach> {
    match caller {
        Caller::User => Ok(Reach::ALL),
        Caller::Agent(subject) => reach(connection, subject, artifact),
        // It sees what was made for it.
        Caller::Outside(id) => {
            let maker = artifact.agent.map(|maker| agent(connection, maker)).transpose()?;
            Ok(Reach { own: maker.is_some_and(|maker| maker.connection == Some(id)), ..Reach::default() })
        }
    }
}

/// With the newest version that this one sees. `None` if there is none.
fn as_seen(connection: &Connection, reach: Reach, artifact: Artifact) -> Result<Option<Artifact>> {
    if reach == Reach::ALL {
        return Ok(Some(artifact));
    }
    let newest = artifacts_store::newest(connection, artifact.id, reach.own, reach.foreign)?;
    let Some(version) = newest else { return Ok(None) };
    if version == artifact.version {
        return Ok(Some(artifact));
    }
    let title = clean_title(&manifest(connection, artifact.id, version)?.0.title);
    Ok(Some(Artifact { title, version, ..artifact }))
}

/// Only if this one may see it.
fn visible(connection: &Connection, caller: Caller, found: Option<Artifact>) -> Result<Artifact> {
    let artifact = found.ok_or_else(artifact_not_found)?;
    let reach = reach_of(connection, caller, &artifact)?;
    as_seen(connection, reach, artifact)?.ok_or_else(artifact_not_found)
}

pub fn artifact(connection: &Connection, caller: Caller, id: ArtifactId) -> Result<ArtifactDetails> {
    let artifact = find(connection, caller, id)?;
    let reach = reach_of(connection, caller, &artifact)?;
    let mut versions = artifacts_store::versions(connection, id)?;
    versions.retain(|version| reach.sees(version.is_foreign()));
    let is_user = caller == Caller::User;
    // Agents get them in a message, once the user has finished.
    let comments = if is_user { artifacts_store::comments(connection, id)? } else { Vec::new() };
    let given = if is_user { receivers(connection, id)? } else { Vec::new() };
    Ok(ArtifactDetails { artifact, versions, comments, given })
}

/// What the user gave this agent or its project, whether or not its home allows that.
pub fn given_to(connection: &Connection, to: Subject) -> Result<Vec<ArtifactId>> {
    artifacts_sharing_store::given_to(connection, to)
}

fn receivers(connection: &Connection, id: ArtifactId) -> Result<Vec<GivenTo>> {
    let read = |(receiver, can_write): (String, bool)| {
        let agent = || receiver.parse().map(Receiver::Agent).map_err(Error::internal);
        let receiver = receiver.parse().map(Receiver::Project).or_else(|_| agent())?;
        Ok(GivenTo { receiver, gift: if can_write { Gift::Write } else { Gift::Read } })
    };
    artifacts_sharing_store::receivers(connection, id)?.into_iter().map(read).collect()
}

pub fn artifact_with_number(connection: &Connection, caller: Caller, number: u32) -> Result<Artifact> {
    let found = artifacts_store::artifact_with_number(connection, number)?;
    visible(connection, caller, found)
}

pub(crate) fn find(connection: &Connection, caller: Caller, id: ArtifactId) -> Result<Artifact> {
    let found = artifacts_store::artifact(connection, id)?;
    visible(connection, caller, found)
}

/// What a version consists of, if this one may see it.
pub fn manifest_for(
    connection: &Connection,
    caller: Caller,
    id: ArtifactId,
    version: u32,
) -> Result<(Manifest, Sealed)> {
    let reach = reach_of(connection, caller, &find(connection, caller, id)?)?;
    let versions = artifacts_store::versions(connection, id)?;
    let known = versions.iter().find(|known| known.number == version);
    if !known.is_some_and(|known| reach.sees(known.is_foreign())) {
        return Err(version_not_found());
    }
    manifest(connection, id, version)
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
    let (manifest, _) = manifest_for(connection, caller, id, version)?;
    if kind_named(&manifest.kind)?.shown != Shown::InFrame {
        let text = "Only web pages need this. Show or download the files of this one.";
        return Err(Error::conflict("not_a_page", text));
    }
    Ok((version, manifest))
}

pub fn settings(connection: &Connection) -> Result<ArtifactSettings> {
    let saved = artifacts_sharing_store::settings(connection)?;
    let (max_mb, hidden, name) = saved.map_or((DEFAULT_MAX_MB, Vec::new(), String::new()), |saved| {
        (saved.max_mb, saved.hidden, saved.name)
    });
    let mut tools = true;
    for name in TOOL_NAMES {
        tools &= is_on(connection, name)?;
    }
    Ok(ArtifactSettings { tools, max_mb, hidden, name })
}
