//! Brings work away from a machine that is about to be gone: to where its repository came from, or else to the hub.

use huxflux_kernel::{Error, Result};
use huxflux_protocol::{Effort, SaveWork, SavedPlace, SavedWork};
use huxflux_vcs::{Capability, Rescued, Unsaved};
use tokio::fs::File;

use crate::{runner_commands::Tools, runner_files::server, runner_lines::Followed};

pub(crate) async fn save_work(tools: &Tools, wanted: SaveWork) -> Result<SavedWork> {
    let place = tools.open(wanted.workspace).await?;
    let Followed { system, workspace, .. } = &place;
    let mut unsaved = system.unsaved(workspace).await?;
    let left_out = std::mem::take(&mut unsaved.left_out);
    unsaved.pieces.retain(|piece| !wanted.known.contains(&piece.0));
    if unsaved.pieces.is_empty() || wanted.effort == Effort::Look {
        return Ok(saved(unsaved, None, left_out));
    }
    let why = if !system.can(Capability::Publish) {
        String::new()
    } else if let Some(secret) = &unsaved.secret {
        format!("It wasn't pushed, because {secret} may hold a password. ")
    } else {
        match system.rescue(workspace, &unsaved, wanted.effort == Effort::Try).await {
            Ok(Rescued { address, lines }) => {
                let place = SavedPlace::Lines { address, lines };
                return Ok(saved(unsaved, Some(place), left_out));
            }
            Err(error) => format!("{} ", error.message()),
        }
    };
    let file = to_hub(tools, &place, &wanted, &unsaved).await;
    let file =
        file.map_err(|error| Error::conflict("work_not_saved", format!("{why}{}", error.message())))?;
    Ok(saved(unsaved, file, left_out))
}

fn saved(unsaved: Unsaved, place: Option<SavedPlace>, left_out: Vec<String>) -> SavedWork {
    let pieces = unsaved.pieces.into_iter().map(|piece| piece.0).collect();
    SavedWork { pieces, place, left_out }
}

async fn to_hub(
    tools: &Tools,
    place: &Followed,
    wanted: &SaveWork,
    unsaved: &Unsaved,
) -> Result<Option<SavedPlace>> {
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
    let name = format!("work-{}.{ending}", wanted.workspace);
    if wanted.effort == Effort::Try {
        return Ok(None);
    }
    let (hash, _) = server.upload(&mut file).await?;
    Ok(Some(SavedPlace::File { hash, name, size }))
}
