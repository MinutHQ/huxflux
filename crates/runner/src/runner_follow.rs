//! Reads something again whenever the files that say it change.

use std::{future::pending, path::PathBuf, sync::Arc, time::Duration};

use async_trait::async_trait;
use futures_util::FutureExt;
use huxflux_kernel::Result;
use huxflux_watcher::{Watch, Watcher};
use tokio::{
    sync::Notify,
    time::{sleep, timeout},
};

/// One operation often changes several files, and a rebase changes one of them for every commit.
const PAUSE: Duration = Duration::from_millis(50);
/// When reading failed, or this machine can't watch files.
const AGAIN: Duration = Duration::from_secs(5);

#[async_trait]
pub(crate) trait Subject: Send + Sync {
    async fn files(&self) -> Result<Vec<PathBuf>>;
    async fn report(&self) -> Result<()>;
}

/// Also reads again after `nudge`. Never returns.
pub(crate) async fn follow(subject: &dyn Subject, watcher: &Watcher, nudge: Arc<Notify>) {
    let mut watch: Option<Watch> = None;
    loop {
        // What changed until now is read below.
        has_changed(watch.as_ref());
        // Watched before it is read, so that no change falls between the two.
        let started = match subject.files().await {
            Ok(files) => watcher.watch(files).await,
            Err(error) => Err(error),
        };
        let can_wait = started.is_ok();
        if let Ok(started) = started {
            // Which files matter can change too. Until the new watch began, only the old one could notice that.
            let is_complete = watch.is_some() && !has_changed(watch.as_ref());
            // The old one is dropped only now, so that folders which both need stay watched.
            watch = Some(started);
            if !is_complete {
                continue;
            }
        }
        let read = subject.report().await;
        // A workspace that is gone keeps what it had. The watch tells if it comes back.
        let is_settled = read.is_ok() || read.is_err_and(|error| error.code() == "workspace_missing");
        if can_wait && is_settled {
            changed(watch.as_ref(), &nudge).await;
        } else {
            // Whether it was the time or a change makes no difference.
            timeout(AGAIN, changed(watch.as_ref(), &nudge)).await.ok();
        }
        sleep(PAUSE).await;
    }
}

fn has_changed(watch: Option<&Watch>) -> bool {
    watch.is_some_and(|watch| watch.changed().now_or_never().is_some())
}

async fn changed(watch: Option<&Watch>, nudge: &Notify) {
    let on_disk = async {
        match watch {
            Some(watch) => watch.changed().await,
            None => pending().await,
        }
    };
    tokio::select! {
        () = on_disk => {}
        () = nudge.notified() => {}
    }
}
