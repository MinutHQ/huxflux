use huxflux_kernel::{FileHash, Result};
use huxflux_store::Tx;

use crate::{
    files_model::{StoredFile, Who, file_not_found},
    files_store,
};

/// Keeps a file for as long as `used_by` needs it, and lets `readers` download it.
///
/// Call it in the transaction that saves what needs the file. Then cleanup can't come in between.
pub fn use_file(
    tx: &mut Tx<'_>,
    owner: Who,
    hash: FileHash,
    readers: &[Who],
    used_by: &str,
) -> Result<StoredFile> {
    let file = files_store::file_for(tx.connection(), owner, hash)?.ok_or_else(file_not_found)?;
    files_store::add_use(tx.connection(), hash, used_by)?;
    for reader in readers {
        files_store::give_access(tx.connection(), hash, *reader)?;
    }
    Ok(file)
}
