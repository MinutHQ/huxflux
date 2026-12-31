//! Brings work away from a machine that is about to be gone, to the hub.

use std::path::PathBuf;

use huxflux_kernel::{Error, Result};
use huxflux_protocol::{Attachment, Effort, SaveWork, SavedFile, SavedWork};
use huxflux_vcs::Unsaved;
use tempfile::TempDir;
use tokio::fs::File;

use crate::{runner_commands::Tools, runner_files::server, runner_lines::Followed};

pub(crate) async fn save_work(tools: &Tools, wanted: SaveWork) -> Result<SavedWork> {
    let place = tools.open(wanted.workspace).await?;
    let mut unsaved = place.system.unsaved(&place.workspace).await?;
    let left_out = std::mem::take(&mut unsaved.left_out);
    unsaved.pieces.retain(|piece| !wanted.known.contains(&piece.0));
    let file = if unsaved.pieces.is_empty() || wanted.effort == Effort::Look {
        None
    } else {
        to_hub(tools, &place, &wanted, &unsaved).await?
    };
    let pieces = unsaved.pieces.into_iter().map(|piece| piece.0).collect();
    Ok(SavedWork { pieces, file, left_out, now: unsaved.now })
}

async fn to_hub(
    tools: &Tools,
    place: &Followed,
    wanted: &SaveWork,
    unsaved: &Unsaved,
) -> Result<Option<SavedFile>> {
    let server = server(&tools.setup)?;
    let folder = tempfile::Builder::new().prefix("rescue-").tempdir_in(&tools.setup.home)?;
    let path = folder.path().join("work");
    let ending = place.system.pack(&place.workspace, unsaved, &path).await?;
    let mut file = File::open(&path).await?;
    let size = file.metadata().await?.len();
    if size > wanted.max_bytes {
        let text =
            format!("The work has {} MB, and the hub takes at most {}.", size >> 20, wanted.max_bytes >> 20);
        return Err(Error::invalid("too_large", text));
    }
    if wanted.effort == Effort::Try {
        return Ok(None);
    }
    let (hash, _) = server.upload(&mut file).await?;
    Ok(Some(SavedFile { hash, name: format!("work-{}.{ending}", wanted.workspace), size }))
}

/// Gets saved work from the hub. The files go with the folder.
pub(crate) async fn fetch_work(tools: &Tools, saved: Vec<SavedFile>) -> Result<(TempDir, Vec<PathBuf>)> {
    let folder = tempfile::Builder::new().prefix("rescue-").tempdir_in(&tools.setup.home)?;
    let mut paths = Vec::new();
    for (at, SavedFile { hash, name, size }) in saved.into_iter().enumerate() {
        let path = folder.path().join(at.to_string());
        server(&tools.setup)?.download(&Attachment { hash, name, size, media_type: None }, &path).await?;
        paths.push(path);
    }
    Ok((folder, paths))
}
