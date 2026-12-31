use huxflux_agents::agent;
use huxflux_commonartifacts::{FORMAT, Maker, Manifest};
use huxflux_files::{StoredFile, Who, stop_using, use_file};
use huxflux_kernel::{AgentId, ArtifactId, Error, Result};
use huxflux_policy::{Caller, Subject};
use huxflux_store::{NewEvent, Tx};
use rusqlite::Connection;
use serde_json::Map;

use crate::{
    artifacts_kinds::{guess, kind_named},
    artifacts_model::{
        Artifact, MAX_FILES, MAX_PER_AGENT, MAX_VERSIONS, NewVersion, Published, Version, check_text,
        check_title, invalid,
    },
    artifacts_pack::{names, pack, same_name},
    artifacts_queries::{find, manifest, settings},
    artifacts_store,
};

/// Under which name `files` knows that this version needs a file.
pub(crate) fn user_of(id: ArtifactId, version: u32) -> String {
    format!("artifact:{id}:{version}")
}

/// Saves a new artifact, or a new version of one. Its files have to be here already, sent by the agent's machine.
pub fn publish_artifact(tx: &mut Tx<'_>, caller: Caller, new: &NewVersion) -> Result<Published> {
    let Caller::Agent(maker) = caller else {
        return Err(Error::denied("agents_only", "Only agents make artifacts."));
    };
    let before = place(tx.connection(), maker, new)?;
    let earlier = match &before {
        Some(artifact) => Some(manifest(tx.connection(), artifact.id, artifact.version)?),
        None => None,
    };
    let id = before.as_ref().map_or_else(ArtifactId::generate, |artifact| artifact.id);
    let number = before.as_ref().map_or(0, |artifact| artifact.version) + 1;
    let files = keep(tx, maker.agent, new, &user_of(id, number))?;
    let manifest = describe(tx.connection(), maker.agent, new, earlier.as_ref().map(|(old, _)| old), &files)?;
    let sealed = manifest.seal().map_err(|problem| invalid(problem.to_string()))?;

    // The answer to the same call may have been lost.
    let same = match (&before, &earlier) {
        (Some(artifact), Some((_, old))) => (old.id == sealed.id).then(|| artifact.clone()),
        _ => just_made(tx.connection(), maker.agent, &sealed.id)?,
    };
    if let Some(Artifact { id: same, number: known, version, .. }) = same {
        stop_using(tx, &user_of(id, number))?;
        return Ok(Published { id: same, number: known, version, is_new: false });
    }
    if let (Some(artifact), Some(base)) = (&before, new.base)
        && artifact.version != base
    {
        return Err(outdated(artifact));
    }

    let now = tx.now().as_millisecond();
    let is_first = before.is_none();
    let mut artifact = Artifact {
        id,
        number: 0,
        kind: manifest.kind.clone(),
        title: manifest.title.clone(),
        agent: maker.agent,
        project: maker.project,
        version: number,
        created_at_ms: now,
        updated_at_ms: now,
    };
    if let Some(Artifact { number, agent, project, created_at_ms, .. }) = before {
        artifact = Artifact { number, agent, project, created_at_ms, ..artifact };
        artifacts_store::set_newest(tx.connection(), &artifact)?;
    } else {
        artifact.number = artifacts_store::add(tx.connection(), &artifact)?;
    }
    let version =
        Version { number, hash: sealed.id, size: manifest.size(), made_by: maker.agent, created_at_ms: now };
    artifacts_store::add_version(tx.connection(), id, &version, &sealed.json)?;
    tx.publish(NewEvent {
        topic: format!("artifact:{id}"),
        kind: if is_first { "artifact.created" } else { "artifact.versioned" },
        actor: Some(caller.name()),
        data: serde_json::to_value(&artifact)?,
    })?;
    Ok(Published { id, number: artifact.number, version: number, is_new: true })
}

/// Which artifact it is for, if there can be one more version. Also asked before any file is sent.
pub(crate) fn place(connection: &Connection, maker: Subject, new: &NewVersion) -> Result<Option<Artifact>> {
    let too_many = |text| Err(Error::conflict("too_many_artifacts", text));
    if let Some(kind) = &new.kind {
        kind_named(kind)?;
    }
    let Some(id) = new.artifact else {
        if new.base.is_some() {
            return Err(invalid("A `base` needs the number of the `artifact`."));
        }
        check_title(new.title.as_deref().unwrap_or_default())?;
        check_text(new.text.as_deref().unwrap_or_default())?;
        if artifacts_store::count_of(connection, maker.agent)? >= MAX_PER_AGENT {
            return too_many(format!("You have {MAX_PER_AGENT} artifacts. Add a version to one of them."));
        }
        return Ok(None);
    };
    let artifact = find(connection, Caller::Agent(maker), id)?;
    let base = new.base.ok_or_else(|| {
        let text = format!("Say which version you changed as `base`. The newest is {}.", artifact.version);
        Error::invalid("base_missing", text)
    })?;
    if base > artifact.version || base.saturating_add(1) < artifact.version {
        return Err(outdated(&artifact));
    }
    if new.kind.as_ref().is_some_and(|kind| *kind != artifact.kind) {
        let text =
            format!("It is of the kind {}, which can't change. Publish a new artifact.", artifact.kind);
        return Err(Error::conflict("other_kind", text));
    }
    if artifact.version >= MAX_VERSIONS {
        return too_many(format!("It has {MAX_VERSIONS} versions already. Publish a new artifact."));
    }
    Ok(Some(artifact))
}

fn outdated(artifact: &Artifact) -> Error {
    let newest = artifact.version;
    let text = format!("Version {newest} is the newest. Read it, add your changes and use it as `base`.");
    Error::conflict("artifact_changed", text)
}

fn just_made(connection: &Connection, agent: AgentId, hash: &str) -> Result<Option<Artifact>> {
    let Some(newest) = artifacts_store::newest_of(connection, agent)? else { return Ok(None) };
    let known = artifacts_store::manifest(connection, newest.id, newest.version)?;
    Ok(known.is_some_and(|(known, _)| known == hash).then_some(newest))
}

fn keep(tx: &mut Tx<'_>, maker: AgentId, new: &NewVersion, user: &str) -> Result<Vec<StoredFile>> {
    if new.files.is_empty() || new.files.len() > MAX_FILES {
        let count = new.files.len();
        return Err(invalid(format!("An artifact has 1 to {MAX_FILES} files. These are {count}.")));
    }
    let owner = Who::Machine(agent(tx.connection(), maker)?.machine);
    let mut files = Vec::with_capacity(new.files.len());
    for file in &new.files {
        files.push(use_file(tx, owner, file.hash, &[Who::User], user)?);
    }
    let max_mb = settings(tx.connection())?.max_mb;
    if files.iter().map(|file| file.size).sum::<u64>() > u64::from(max_mb) << 20 {
        return Err(Error::invalid("too_large", format!("An artifact has at most {max_mb} MB.")));
    }
    Ok(files)
}

fn describe(
    connection: &Connection,
    maker: AgentId,
    new: &NewVersion,
    old: Option<&Manifest>,
    files: &[StoredFile],
) -> Result<Manifest> {
    let names = names(&new.files);
    if let Some(name) = same_name(&names) {
        return Err(invalid(format!("There are two files called {name}.")));
    }
    let kind = match (&new.kind, old) {
        (Some(kind), _) => kind_named(kind)?,
        (None, Some(old)) => kind_named(&old.kind)?,
        (None, None) => guess(&names),
    };
    let files: Vec<_> = names.iter().zip(files).map(|(name, file)| pack(name, file)).collect();
    let title = new.title.as_deref().or(old.map(|old| old.title.as_str())).unwrap_or_default();
    let text = new.text.as_deref().or(old.map(|old| old.text.as_str())).unwrap_or_default();
    Ok(Manifest {
        format: FORMAT,
        kind: kind.id.into(),
        title: check_title(title)?,
        entry: kind.entry(&files)?,
        files,
        text: check_text(text)?,
        preview: None,
        network: Vec::new(),
        made_by: Some(Maker { name: agent(connection, maker)?.name }),
        data: old.and_then(|old| old.data.clone()),
        more: Map::new(),
    })
}
