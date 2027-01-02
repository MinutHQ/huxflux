//! The paths in a folder, shared by searches that follow each other while somebody types.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use huxflux_kernel::Result;
use tokio::time::{Instant, sleep};

use crate::runner_commands::lock;

/// A new file is found after this time at the latest.
const KEPT: Duration = Duration::from_secs(2);

/// A folder, and for a repository without a workspace where the work would start.
pub(crate) type Listed = (PathBuf, Option<String>);

#[derive(Clone, Default)]
pub(crate) struct Listings(Arc<Mutex<HashMap<Listed, Arc<Listing>>>>);

struct Listing {
    begun: Instant,
    /// Locked while it is loaded, so the others wait for the same one.
    paths: tokio::sync::Mutex<Option<Arc<Vec<String>>>>,
}

impl Listings {
    /// `load` runs only if nobody has just asked for the same.
    pub(crate) async fn get(
        &self,
        what: Listed,
        load: impl Future<Output = Result<Vec<String>>>,
    ) -> Result<Arc<Vec<String>>> {
        self.forget_old();
        let new = || Arc::new(Listing { begun: Instant::now(), paths: tokio::sync::Mutex::default() });
        let listing = Arc::clone(lock(&self.0).entry(what).or_insert_with(new));
        let mut known = listing.paths.lock().await;
        if let Some(paths) = &*known {
            return Ok(Arc::clone(paths));
        }
        let paths = Arc::new(load.await?);
        *known = Some(Arc::clone(&paths));
        let all = self.clone();
        // Those of a large repository take several megabytes.
        tokio::spawn(async move {
            sleep(KEPT).await;
            all.forget_old();
        });
        Ok(paths)
    }

    fn forget_old(&self) {
        lock(&self.0).retain(|_, listing| listing.begun.elapsed() < KEPT);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use huxflux_kernel::Error;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn searches_share_one_listing_for_a_moment() {
        let (listings, count) = (Listings::default(), AtomicUsize::new(0));
        let get = async |folder: &str, base: Option<&str>| {
            let load = async {
                sleep(Duration::from_millis(500)).await;
                Ok(vec![count.fetch_add(1, Ordering::Relaxed).to_string()])
            };
            listings.get((folder.into(), base.map(Into::into)), load).await.unwrap()[0].clone()
        };
        let both = tokio::join!(get("a", None), get("a", None));
        assert_eq!(both, ("0".into(), "0".into()));
        assert_eq!(get("a", None).await, "0");
        assert_eq!(get("a", Some("other")).await, "1");
        assert_eq!(get("b", None).await, "2");
        sleep(KEPT).await;
        assert_eq!(get("a", None).await, "3");
        sleep(KEPT * 2).await;
        assert_eq!(lock(&listings.0).len(), 0, "nothing stays in memory");
    }

    #[tokio::test]
    async fn a_failure_is_not_kept() {
        let listings = Listings::default();
        let failed = listings.get(("a".into(), None), async { Err(Error::invalid("x", "x")) }).await;
        assert!(failed.is_err());
        assert_eq!(*listings.get(("a".into(), None), async { Ok(vec![]) }).await.unwrap(), [""; 0]);
    }
}
