use huxflux_kernel::Result;
use rusqlite::Connection;

use crate::{importer_model::Import, importer_store};

/// The last one, if there was any.
pub fn import(connection: &Connection) -> Result<Option<Import>> {
    importer_store::import(connection)
}
