use huxflux_agents::agent;
use huxflux_documents::{Kind, LARGEST, merged};
use huxflux_files::{Files, StoredFile, Who, file_for, save_file, stop_using};
use huxflux_kernel::{Error, Result};
use huxflux_policy::{Caller, Subject};
use huxflux_store::Tx;
use rusqlite::Connection;

use crate::{
    artifacts_kinds::kind_named,
    artifacts_model::{Artifact, NewVersion},
    artifacts_pack::{names, pack},
    artifacts_queries::{find, manifest},
    artifacts_store,
    commands::save_edited::text_of,
};

/// Kinds of which two changes can be put together.
const MERGED: [(&str, Kind); 2] = [("markdown", Kind::Markdown), ("html", Kind::Html)];
const USER: &str = "merging";

/// Whether an agent that changed this version can still publish: people only edited it since, and both fit together.
pub(crate) fn can_merge(connection: &Connection, artifact: &Artifact, base: u32) -> Result<bool> {
    if merged_as(artifact).is_none() {
        return Ok(false);
    }
    let versions = artifacts_store::versions(connection, artifact.id)?;
    let is_there = versions.iter().any(|version| version.number == base && !version.deleted);
    let mut later = versions.iter().filter(|version| version.number > base);
    Ok(is_there && later.all(|version| !version.edited_by.is_empty() && !version.deleted))
}

fn merged_as(artifact: &Artifact) -> Option<Kind> {
    MERGED.into_iter().find(|(kind, _)| *kind == artifact.kind).map(|(_, kind)| kind)
}

/// Puts what people edited since `base` into what the agent wants to publish. Returns whether it did.
pub(crate) fn merge_edits(
    tx: &mut Tx<'_>,
    files: &Files,
    maker: Subject,
    new: &mut NewVersion,
) -> Result<bool> {
    let (Some(id), Some(base)) = (new.artifact, new.base) else { return Ok(false) };
    let artifact = find(tx.connection(), Caller::Agent(maker), id)?;
    if base >= artifact.version || !can_merge(tx.connection(), &artifact, base)? {
        return Ok(false);
    }
    let owner = Who::Machine(agent(tx.connection(), maker.agent)?.machine);
    let Some(place) = entry_of(tx.connection(), new, &artifact.kind, owner)? else { return Ok(false) };
    let Some(file) = new.files.get_mut(place) else { return Ok(false) };
    let read = |version| text_of(files, &manifest(tx.connection(), id, version)?.0, LARGEST);
    let (old, edited) = (read(base)?, read(artifact.version)?);
    let content = files.start_of(file.hash, LARGEST as u64 + 1)?;
    let Ok(theirs) = String::from_utf8(content) else { return Ok(false) };
    if theirs.len() > LARGEST {
        return Ok(false);
    }
    let Some(kind) = merged_as(&artifact) else { return Ok(false) };
    let Some(together) = merged(kind, &old, &edited, &theirs) else { return Ok(false) };
    file.hash = save_file(tx, files, together.as_bytes(), owner, USER)?.hash;
    // The version that is saved right after this needs it.
    stop_using(tx, USER)?;
    new.base = Some(artifact.version);
    Ok(true)
}

/// Which of the files will open first. `None` if something is wrong with them, which publishing then says.
fn entry_of(connection: &Connection, new: &NewVersion, kind: &str, owner: Who) -> Result<Option<usize>> {
    let names = names(&new.files);
    let mut files = Vec::with_capacity(names.len());
    for (name, file) in names.iter().zip(&new.files) {
        let Some(StoredFile { hash, size, media_type }) = file_for(connection, owner, file.hash)? else {
            return Ok(None);
        };
        files.push(pack(name, &StoredFile { hash, size, media_type }));
    }
    let entry = match kind_named(kind)?.entry(&files) {
        Ok(entry) => entry,
        Err(error) if error.code() == "wrong_files" => return Ok(None),
        Err(error) => return Err(Error::internal(std::io::Error::other(error.to_string()))),
    };
    Ok(names.iter().position(|name| *name == entry))
}
