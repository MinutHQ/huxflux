use huxflux_agents::agent;
use huxflux_commonartifacts::{By, Collection, FORMAT, Maker, Manifest, Rights, Sealed, Sees};
use huxflux_files::{StoredFile, Who, stop_using, use_file};
use huxflux_kernel::{AgentId, ArtifactId, Error, Result};
use huxflux_policy::{Caller, Subject};
use huxflux_store::{NewEvent, Tx};
use rusqlite::Connection;
use serde_json::Map;

use crate::{
    artifacts_events::ArtifactEvent,
    artifacts_kinds::{guess, kind_named},
    artifacts_model::{
        Artifact, MAX_FILES, MAX_PER_AGENT, MAX_VERSIONS, NewVersion, Origin, Published, Version, check_text,
        check_title, clean_title, invalid,
    },
    artifacts_pack::{names, pack, same_name},
    artifacts_queries::{find, manifest, reach, settings},
    artifacts_records_store::{keep_own, start_again},
    artifacts_store::{self, Key},
    artifacts_versions_store,
    artifacts_worker::offer_data_tool,
    commands::merge_edits::can_merge,
};

/// Under which name `files` knows that this version needs a file.
pub(crate) fn user_of(id: ArtifactId, version: u32) -> String {
    format!("artifact:{id}:{version}")
}

/// The other way round. `None` for what isn't an artifact.
pub(crate) fn artifact_in(user: &str) -> Option<ArtifactId> {
    user.strip_prefix("artifact:")?.split(':').next()?.parse().ok()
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
    let number = artifacts_versions_store::next_number(tx.connection(), id)?;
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

    if artifacts_versions_store::is_deleted(tx.connection(), id, &sealed.id)? {
        return Err(Error::conflict(
            "version_deleted",
            "The user deleted this version. Don't publish it again.",
        ));
    }
    let artifact = before.unwrap_or_else(|| Artifact {
        id,
        number: 0,
        kind: manifest.kind.clone(),
        title: String::new(),
        agent: Some(maker.agent),
        project: maker.project,
        origin: Origin::Here,
        agents: Rights::default(),
        pushed_by: None,
        home_agents: None,
        version: 0,
        created_at_ms: 0,
        updated_at_ms: 0,
    });
    let new = Fresh { manifest, sealed, author: Author::Agent(maker.agent) };
    let Artifact { id, number, version, .. } = save(tx, artifact, new, None)?;
    Ok(Published { id, number, version, is_new: true })
}

pub(crate) enum Author {
    /// One of this hub.
    Agent(AgentId),
    Elsewhere(By),
    /// This is only a copy of what its home has.
    Home(By),
    /// People who edited it here. `is_own` if they began with one that agents of this hub may see.
    Together {
        by: Vec<By>,
        is_own: bool,
    },
}

/// A version that has passed all checks.
pub(crate) struct Fresh {
    pub(crate) manifest: Manifest,
    pub(crate) sealed: Sealed,
    pub(crate) author: Author,
}

/// Adds it as the newest version, of a new artifact if this one has no number yet. Its files are in use already.
pub(crate) fn save(tx: &mut Tx<'_>, artifact: Artifact, new: Fresh, key: Option<&Key>) -> Result<Artifact> {
    let now = tx.now().as_millisecond();
    let Fresh { manifest: new, sealed, author } = new;
    let (is_first, last) = (artifact.number == 0, artifact.version);
    let mut artifact = Artifact {
        version: artifacts_versions_store::next_number(tx.connection(), artifact.id)?,
        title: clean_title(&new.title),
        updated_at_ms: now,
        ..artifact
    };
    if is_first {
        artifact.created_at_ms = now;
        artifact.number = artifacts_store::add(tx.connection(), &artifact, key)?;
    } else {
        let (old, _) = manifest(tx.connection(), artifact.id, last)?;
        keep_promises(tx, artifact.id, &old, &new)?;
        artifacts_store::set_newest(tx.connection(), &artifact)?;
    }
    let actor = match &author {
        Author::Agent(agent) => Some(agent.to_string()),
        Author::Together { .. } => Some(Caller::User.name()),
        Author::Elsewhere(_) | Author::Home(_) => None,
    };
    let copied = matches!(author, Author::Home(_));
    let (made_by, by, edited_by, is_own) = match author {
        Author::Agent(agent) => (Some(agent), None, Vec::new(), false),
        Author::Elsewhere(by) | Author::Home(by) => (None, Some(by), Vec::new(), false),
        Author::Together { by, is_own } => (None, by.first().cloned(), by, is_own),
    };
    let version = Version {
        number: artifact.version,
        hash: sealed.id,
        size: new.size(),
        made_by,
        by,
        edited_by,
        is_own,
        copied,
        deleted: false,
        created_at_ms: now,
    };
    artifacts_store::add_version(tx.connection(), artifact.id, &version, &sealed.json)?;
    offer_data_tool(tx)?;
    let happened = if is_first { ArtifactEvent::Created } else { ArtifactEvent::Versioned };
    tx.publish(NewEvent::new(format!("artifact:{}", artifact.id), actor, &happened(artifact.clone()))?)?;
    Ok(artifact)
}

/// Records that only their person could see stay so. Whoever follows them starts again under the new rules.
fn keep_promises(tx: &Tx<'_>, id: ArtifactId, old: &Manifest, new: &Manifest) -> Result<()> {
    if old.data == new.data {
        return Ok(());
    }
    let is_own = |(_, rules): &(&String, &Collection)| rules.see == Sees::Own;
    for (name, _) in new.data.iter().flatten().filter(is_own) {
        keep_own(tx.connection(), id, name)?;
    }
    start_again(tx.connection(), id)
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
    if !reach(connection, maker, &artifact)?.write {
        let text = "You can only read this artifact. Publish a new one, or ask the user.";
        return Err(Error::denied("read_only", text));
    }
    let newest = artifacts_store::artifact(connection, id)?.map(|artifact| artifact.version);
    if newest != Some(artifact.version) {
        let text = "The user has a newer version from another system, which you can't see. Ask the user.";
        return Err(Error::conflict("newer_elsewhere", text));
    }
    let base = new.base.ok_or_else(|| {
        let text = format!("Say which version you changed as `base`. The newest is {}.", artifact.version);
        Error::invalid("base_missing", text)
    })?;
    let is_repeated = base.saturating_add(1) == artifact.version;
    if base > artifact.version
        || (base < artifact.version && !is_repeated && !can_merge(connection, &artifact, base)?)
    {
        return Err(outdated(&artifact));
    }
    if new.kind.as_ref().is_some_and(|kind| *kind != artifact.kind) {
        let text =
            format!("It is of the kind {}, which can't change. Publish a new artifact.", artifact.kind);
        return Err(Error::conflict("other_kind", text));
    }
    if artifacts_versions_store::count_published(connection, id)? >= MAX_VERSIONS {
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
        data: match &new.data {
            Some(data) => (!data.is_empty()).then(|| data.clone()),
            None => old.and_then(|old| old.data.clone()),
        },
        more: Map::new(),
    })
}
