use huxflux_kernel::{FileHash, Result};
use huxflux_store::Tx;

use crate::{
    files_disk::Files,
    files_model::{StoredFile, Who},
    files_pictures::look,
    files_store,
};

/// Stores something small that is already in memory, such as an image from an agent.
///
/// The limits don't apply: it has arrived, and refusing it would lose it.
pub fn save_file(
    tx: &mut Tx<'_>,
    files: &Files,
    content: &[u8],
    reader: Who,
    used_by: &str,
) -> Result<StoredFile> {
    let (media_type, pixels) = look(content);
    let file = StoredFile { hash: FileHash::of(content), size: content.len() as u64, media_type, pixels };
    if !files_store::exists(tx.connection(), file.hash)? {
        files.write(file.hash, content)?;
    }
    files_store::add_file(tx.connection(), &file, tx.now().as_millisecond())?;
    files_store::give_access(tx.connection(), file.hash, reader)?;
    files_store::add_use(tx.connection(), file.hash, used_by)?;
    Ok(file)
}
