use huxflux_kernel::{FileHash, Result};
use rusqlite::Connection;

use crate::{
    files_model::{StoredFile, Who},
    files_store,
};

/// What is known of a file. `None` too if this one has no access to it.
pub fn file_for(connection: &Connection, who: Who, hash: FileHash) -> Result<Option<StoredFile>> {
    files_store::file_for(connection, who, hash)
}

/// What needs this file now, as it was named to `use_file`.
pub fn uses_of(connection: &Connection, hash: FileHash) -> Result<Vec<String>> {
    files_store::uses_of(connection, hash)
}
