use axum::body::Body;
use futures_util::StreamExt;
use huxflux_kernel::{Error, FileHash, Result};
use huxflux_store::Store;

use crate::{
    commands::start_upload::{check_size, check_space},
    files_disk::Files,
    files_model::Who,
    files_store,
};

/// Collected before it is saved, because a body can come in very small pieces.
const PART: usize = 1024 * 1024;

/// Saves a whole file that arrives in one request. It is refused if its content has another hash or size.
///
/// Each request has its own copy until it is complete, so two at once can't disturb each other.
pub async fn receive_file(
    store: &Store,
    files: &Files,
    who: Who,
    hash: FileHash,
    size: u64,
    content: Body,
) -> Result<()> {
    check_size(files, size)?;
    let (all, max_total) = (files.clone(), files.limits.max_total);
    let start = store.write(move |tx| {
        let (connection, now) = (tx.connection(), tx.now().as_millisecond());
        if files_store::file_for(connection, who, hash)?.is_some() {
            files_store::touch(connection, hash, now)?;
            return Ok(None);
        }
        check_space(connection, hash, who, size, max_total)?;
        Ok(Some(all.arriving()?))
    });
    let Some(mut arriving) = start.await? else { return Ok(()) };
    let (mut content, mut arrived, mut part) = (content.into_data_stream(), 0, Vec::new());
    while let Some(piece) = content.next().await {
        let piece = piece.map_err(|_| cut_off())?;
        arrived += piece.len() as u64;
        if arrived > size {
            return Err(Error::invalid("wrong_size", "There is more of this file than announced."));
        }
        part.extend_from_slice(&piece);
        if part.len() >= PART {
            arriving.add(&part).await?;
            part.clear();
        }
    }
    arriving.add(&part).await?;
    if arrived < size {
        return Err(cut_off());
    }
    let (file, path) = arriving.finish().await?;
    if file.hash != hash {
        return Err(Error::invalid("wrong_hash", "The content doesn't match its hash."));
    }
    let all = files.clone();
    let keep = store.write(move |tx| {
        let connection = tx.connection();
        // Others may have used the space since the start.
        check_space(connection, hash, who, size, max_total)?;
        all.keep(path, hash)?;
        files_store::add_file(connection, &file, tx.now().as_millisecond())?;
        files_store::give_access(connection, hash, who)
    });
    keep.await
}

fn cut_off() -> Error {
    Error::invalid("cut_off", "The end of the file is missing.")
}
