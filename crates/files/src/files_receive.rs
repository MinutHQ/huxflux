use axum::body::Body;
use futures_util::StreamExt;
use huxflux_kernel::{Error, FileHash, Result};
use huxflux_web::Web;

use crate::{
    commands::{add_part::add_part, start_upload::start_upload},
    files_disk::Files,
    files_model::{Place, Who},
};

/// Collected before it is saved, because a body can come in very small pieces.
const PART: usize = 1024 * 1024;

/// Saves a whole file that arrives in one request. It is refused if its content has another hash or size.
///
/// What came with an earlier try stays, and is skipped.
pub async fn receive_file(
    web: &Web,
    files: &Files,
    who: Who,
    hash: FileHash,
    size: u64,
    content: Body,
) -> Result<()> {
    let known = start_upload(files, &web.store, who, hash, size).await?;
    if known.present {
        return Ok(());
    }
    let mut content = content.into_data_stream();
    let (mut arrived, mut saved, mut part) = (0, known.received, Vec::new());
    loop {
        let piece = content.next().await.transpose().map_err(|_| cut_off())?;
        let is_over = piece.is_none();
        let piece = piece.unwrap_or_default();
        let skipped = usize::try_from(known.received.saturating_sub(arrived)).unwrap_or(usize::MAX);
        arrived += piece.len() as u64;
        if arrived > size {
            return Err(Error::invalid("wrong_size", "There is more of this file than announced."));
        }
        part.extend_from_slice(piece.get(skipped.min(piece.len())..).unwrap_or_default());
        if is_over && arrived < size {
            return Err(cut_off());
        }
        if part.len() < PART && !is_over {
            continue;
        }
        let place = Place { start: saved, total: size };
        saved += part.len() as u64;
        let (store, files, part) = (web.store.clone(), files.clone(), std::mem::take(&mut part));
        // It goes on when the client disconnects.
        let added = web.tasks.spawn(async move { add_part(&files, &store, who, hash, place, &part).await });
        if added.await.map_err(Error::internal)??.present {
            return Ok(());
        }
        if is_over {
            return Err(cut_off());
        }
    }
}

fn cut_off() -> Error {
    Error::invalid("cut_off", "The end of the file is missing.")
}
