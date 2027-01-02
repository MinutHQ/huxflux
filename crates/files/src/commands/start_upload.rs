use huxflux_kernel::{Error, FileHash, Result};
use huxflux_store::Store;
use rusqlite::Connection;

use crate::{
    commands::add_part::finish,
    files_disk::Files,
    files_model::{Upload, Who},
    files_store,
};

pub(crate) fn check_size(files: &Files, size: u64) -> Result<()> {
    if size > files.limits.max_file {
        let text = format!("A file can have at most {} MB.", files.limits.max_file / 1024 / 1024);
        return Err(Error::invalid("file_too_large", text));
    }
    Ok(())
}

pub(crate) fn check_space(
    connection: &Connection,
    hash: FileHash,
    who: Who,
    size: u64,
    max_total: u64,
) -> Result<()> {
    if files_store::total_without(connection, hash, who)?.saturating_add(size) > max_total {
        let text = "There is no space left for files. The limit is in the hub's settings.";
        return Err(Error::conflict("storage_full", text));
    }
    Ok(())
}

/// Tells how much of this file is here, and keeps that much for a day.
///
/// A file that only others have uploaded counts as missing, or anyone could find out what they have.
pub(crate) async fn start_upload(
    files: &Files,
    store: &Store,
    who: Who,
    hash: FileHash,
    size: u64,
) -> Result<Upload> {
    check_size(files, size)?;
    let max_total = files.limits.max_total;
    let present = store
        .write(move |tx| {
            let (connection, now) = (tx.connection(), tx.now().as_millisecond());
            if files_store::file_for(connection, who, hash)?.is_some() {
                files_store::touch(connection, hash, now)?;
                return Ok(true);
            }
            check_space(connection, hash, who, size, max_total)?;
            files_store::save_upload(connection, hash, who, size, now)?;
            Ok(false)
        })
        .await?;
    if present {
        return Ok(Upload { hash, size, received: size, present });
    }
    let unfinished = files.claim_upload(hash, who)?;
    let received = unfinished.received().await?;
    if received < size {
        return Ok(Upload { hash, size, received, present: false });
    }
    // All of it is here, but the hub stopped before it could check it. Or the file is empty.
    match finish(files, store, who, hash, size, unfinished).await {
        Err(error) if error.code() == "wrong_hash" => {
            store
                .write(move |tx| {
                    files_store::save_upload(tx.connection(), hash, who, size, tx.now().as_millisecond())
                })
                .await?;
            Ok(Upload { hash, size, received: 0, present: false })
        }
        finished => finished,
    }
}
