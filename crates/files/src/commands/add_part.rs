use huxflux_kernel::{Error, FileHash, Result};
use huxflux_store::Store;

use crate::{
    files_disk::{Files, Unfinished},
    files_model::{Place, Upload, Who},
    files_store,
};

/// Adds the next part of a file. With the last one, the file is checked and can be used.
///
/// Must not be cancelled halfway, or the end of this part could mix with the next one.
pub(crate) async fn add_part(
    files: &Files,
    store: &Store,
    who: Who,
    hash: FileHash,
    place: Place,
    content: &[u8],
) -> Result<Upload> {
    let unfinished = files.claim_upload(hash, who)?;
    let known = store.write(move |tx| {
        let (connection, now) = (tx.connection(), tx.now().as_millisecond());
        if let Some(size) = files_store::touch_upload(connection, hash, who, now)? {
            return Ok((size, false));
        }
        // Someone may send the same content twice at once, and the other one was faster.
        let file = files_store::file_for(connection, who, hash)?.ok_or_else(|| {
            Error::not_found("upload_not_started", "Ask first how much of this file the hub has.")
        })?;
        Ok((file.size, true))
    });
    let (size, present) = known.await?;
    if place.total != size {
        let text = format!("This file was announced with {size} bytes.");
        return Err(Error::conflict("wrong_size", text));
    }
    if present {
        return Ok(Upload { hash, size, received: size, present });
    }
    let received = unfinished.received().await?;
    if place.start != received {
        let text = format!("The next part starts at byte {received}.");
        return Err(Error::conflict("wrong_start", text));
    }
    unfinished.add(content).await?;
    let received = received + content.len() as u64;
    if received < size {
        return Ok(Upload { hash, size, received, present: false });
    }
    finish(files, store, who, hash, size, unfinished).await
}

pub(crate) async fn finish(
    files: &Files,
    store: &Store,
    who: Who,
    hash: FileHash,
    size: u64,
    unfinished: Unfinished,
) -> Result<Upload> {
    let file = unfinished.check().await?;
    if file.hash != hash {
        unfinished.discard().await?;
        store.write(move |tx| files_store::remove_upload(tx.connection(), hash, who)).await?;
        let text = "The content doesn't match its hash. Upload it again from the start.";
        return Err(Error::invalid("wrong_hash", text));
    }
    let files = files.clone();
    store
        .write(move |tx| {
            unfinished.complete(&files, hash)?;
            files_store::add_file(tx.connection(), &file, tx.now().as_millisecond())?;
            files_store::give_access(tx.connection(), hash, who)?;
            files_store::remove_upload(tx.connection(), hash, who)
        })
        .await?;
    Ok(Upload { hash, size, received: size, present: true })
}
