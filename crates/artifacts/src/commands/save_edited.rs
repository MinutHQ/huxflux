use huxflux_commonartifacts::{By, Manifest};
use huxflux_files::{Files, Who, save_file, use_file};
use huxflux_kernel::{ArtifactId, Error, FileHash, Result};
use huxflux_store::Tx;

use crate::{
    artifacts_model::{Artifact, MAX_EDITED, Origin, Published, artifact_not_found, invalid},
    artifacts_queries::manifest,
    artifacts_store, artifacts_versions_store,
    commands::{
        publish_artifact::{Author, Fresh, save, user_of},
        receive_version::unchanged,
    },
};

/// What people wrote together.
#[derive(Clone, Debug)]
pub struct Edited {
    pub artifact: ArtifactId,
    /// The version that it continues. It has to be the newest.
    pub base: u32,
    /// Of the file that opens first. Everything else stays as it is.
    pub content: String,
    /// Everyone who took part.
    pub by: Vec<By>,
}

/// The newest version of an artifact that can be edited here, with what it consists of.
pub fn to_edit(tx: &Tx<'_>, id: ArtifactId) -> Result<(Artifact, Manifest)> {
    let artifact = artifacts_store::artifact(tx.connection(), id)?.ok_or_else(artifact_not_found)?;
    if artifact.origin == Origin::Elsewhere {
        let text = "This is a copy, and its home is another server. Edit it there.";
        return Err(Error::conflict("edited_elsewhere", text));
    }
    let (manifest, _) = manifest(tx.connection(), id, artifact.version)?;
    Ok((artifact, manifest))
}

/// The file that opens first, as text. Fails if it isn't text, or has more than `most` bytes.
pub fn text_of(files: &Files, manifest: &Manifest, most: usize) -> Result<String> {
    let file = manifest.file(&manifest.entry).ok_or_else(|| invalid("It has no file to open."))?;
    if file.size > most as u64 {
        let text = format!("Only files of up to {} MB can be edited together.", most >> 20);
        return Err(Error::invalid("too_large_to_edit", text));
    }
    let content = files.start_of(file.sha256.parse().map_err(Error::internal)?, file.size)?;
    String::from_utf8(content).map_err(|_| Error::invalid("not_text", "This file isn't text."))
}

/// Saves the next version, which the user's agents see like the one before. Does nothing if nothing is different.
/// Whoever calls it has checked each change.
pub fn save_edited(tx: &mut Tx<'_>, files: &Files, edited: Edited) -> Result<Published> {
    let (artifact, mut new) = to_edit(tx, edited.artifact)?;
    if artifact.version != edited.base {
        return Err(Error::conflict("artifact_changed", "There is a newer version."));
    }
    let hash = FileHash::of(edited.content.as_bytes()).to_string();
    let entry = new.entry.clone();
    let Some(file) = new.files.iter_mut().find(|file| file.path == entry) else {
        return Err(invalid("It has no file to open."));
    };
    if file.sha256 == hash {
        return Ok(unchanged(&artifact));
    }
    (file.sha256, file.size) = (hash, edited.content.len() as u64);
    let number = artifacts_versions_store::next_number(tx.connection(), artifact.id)?;
    if number > MAX_EDITED {
        let text = format!("It has {MAX_EDITED} versions already.");
        return Err(Error::conflict("too_many_artifacts", text));
    }
    let sealed = new.seal().map_err(|problem| invalid(problem.to_string()))?;
    let user = user_of(artifact.id, number);
    save_file(tx, files, edited.content.as_bytes(), Who::User, &user)?;
    for file in new.files.iter().filter(|file| file.path != entry) {
        use_file(tx, Who::User, file.sha256.parse().map_err(Error::internal)?, &[], &user)?;
    }
    let versions = artifacts_store::versions(tx.connection(), artifact.id)?;
    let is_own = versions.last().is_some_and(|last| !last.is_foreign());
    let author = Author::Together { by: edited.by, is_own };
    let saved = save(tx, artifact, Fresh { manifest: new, sealed, author }, None)?;
    Ok(Published { is_new: true, ..unchanged(&saved) })
}
