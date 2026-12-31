use huxflux_kernel::{FileHash, Result};
use huxflux_store::Tx;

use crate::{files_model::Who, files_store};

/// Which of these this one still has to send. The others stay for at least a day, so that none disappears before
/// something uses it.
pub fn find_missing(tx: &mut Tx<'_>, who: Who, hashes: &[FileHash]) -> Result<Vec<FileHash>> {
    let now_ms = tx.now().as_millisecond();
    let mut missing = Vec::new();
    for hash in hashes {
        if files_store::file_for(tx.connection(), who, *hash)?.is_some() {
            files_store::touch(tx.connection(), *hash, now_ms)?;
        } else if !missing.contains(hash) {
            missing.push(*hash);
        }
    }
    Ok(missing)
}
