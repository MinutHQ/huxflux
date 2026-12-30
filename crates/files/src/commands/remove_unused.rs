use huxflux_kernel::Result;
use huxflux_store::Store;

use crate::{files_disk::Files, files_store};

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

impl Files {
    /// Removes files that nothing has used for a day, and uploads that nobody continued for as long.
    pub async fn remove_unused(&self, store: &Store, now_ms: i64) -> Result<()> {
        let forgotten =
            store.write(move |tx| files_store::remove_untouched_since(tx.connection(), now_ms - DAY_MS));
        forgotten.await?;
        // Second, and by what is on disk, so a crash in between leaves nothing behind forever.
        let (complete, unfinished) = self.all().await?;
        let files = self.clone();
        store
            .write(move |tx| {
                for hash in complete {
                    // Files also appear only in a write, so this can't be one that has just arrived.
                    if !files_store::exists(tx.connection(), hash)? {
                        files.remove(hash)?;
                    }
                }
                for (hash, who) in unfinished {
                    if let Some(upload) = files.claim(&hash, &who)
                        && !files_store::has_upload(tx.connection(), &hash, &who)?
                    {
                        upload.remove()?;
                    }
                }
                Ok(())
            })
            .await
    }
}
