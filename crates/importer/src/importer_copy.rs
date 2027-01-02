//! The earlier database is copied and only the copy is opened, because opening a database can change its folder.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

use huxflux_kernel::{Error, Result};
use rusqlite::Connection;
use tempfile::TempDir;
use tokio::{fs, sync::Mutex, task::spawn_blocking};

use crate::{importer_earlier_store, importer_model::check_version};

const NAME: &str = "huxflux.db";
/// What was written last can still be in the second one.
const FILES: [&str; 2] = [NAME, "huxflux.db-wal"];

/// Removed when it is dropped.
#[derive(Clone)]
pub(crate) struct EarlierDatabase {
    connection: Arc<Mutex<Connection>>,
    _folder: Arc<TempDir>,
}

impl EarlierDatabase {
    /// `copies` has to be a folder that only the user can read.
    pub(crate) async fn copy(from: &Path, copies: &Path) -> Result<Self> {
        if !fs::try_exists(from.join(NAME)).await.unwrap_or(false) {
            let text = format!("There is no data of an earlier Huxflux in {}.", from.display());
            return Err(Error::not_found("no_earlier_data", text));
        }
        fs::create_dir_all(copies).await?;
        let folder = TempDir::new_in(copies)?;
        let before = states(from).await;
        for name in FILES {
            if fs::try_exists(from.join(name)).await? {
                fs::copy(from.join(name), folder.path().join(name)).await?;
            }
        }
        if states(from).await != before {
            let text =
                "The data changed while it was read, so the earlier Huxflux still runs. Stop it first.";
            return Err(Error::conflict("earlier_is_running", text));
        }
        let path = folder.path().join(NAME);
        let connection = spawn_blocking(move || Connection::open(path)).await??;
        let database = Self { connection: Arc::new(Mutex::new(connection)), _folder: Arc::new(folder) };
        check_version(database.read(importer_earlier_store::version).await?)?;
        Ok(database)
    }

    pub(crate) async fn read<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let connection = Arc::clone(&self.connection).lock_owned().await;
        spawn_blocking(move || work(&connection)).await?.map_err(|error| {
            tracing::warn!("reading earlier data failed: {error}");
            Error::invalid("damaged", "The database of the earlier Huxflux is damaged and can't be read.")
        })
    }
}

async fn states(folder: &Path) -> Vec<Option<(u64, SystemTime)>> {
    let mut states = Vec::new();
    for name in FILES {
        let found = fs::metadata(folder.join(name)).await.ok();
        states.push(found.and_then(|found| Some((found.len(), found.modified().ok()?))));
    }
    states
}

/// Copies that a killed hub left behind.
pub(crate) async fn remove_copies(copies: PathBuf) {
    if let Err(error) = fs::remove_dir_all(&copies).await
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("removing copies of earlier data failed: {error}");
    }
}
