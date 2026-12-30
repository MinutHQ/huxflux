//! Which workspaces apps show now. Machines watch files only for those.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use huxflux_kernel::{Error, Result, WorkspaceId};
use huxflux_store::Tx;
use huxflux_web::Web;
use tokio::time::sleep;

use crate::{workspaces_changes::set_shown, workspaces_store};

/// An app that connects again or goes back to the same workspace finds the list still up to date.
const LINGER: Duration = Duration::from_secs(10);

/// One for the whole hub. Copies are the same list.
#[derive(Clone, Debug)]
pub struct Viewers {
    count: Arc<Mutex<HashMap<WorkspaceId, usize>>>,
    linger: Duration,
}

impl Default for Viewers {
    fn default() -> Self {
        Self::new(LINGER)
    }
}

/// Keeps the changed files of some workspaces up to date until it is dropped.
pub struct Showing {
    viewers: Viewers,
    web: Web,
    workspaces: Vec<WorkspaceId>,
}

impl Viewers {
    pub fn new(linger: Duration) -> Self {
        Self { count: Arc::default(), linger }
    }

    /// Call it before clients can connect. Those from before a restart are gone.
    pub fn start(tx: &mut Tx<'_>) -> Result<()> {
        for id in workspaces_store::shown(tx.connection())? {
            set_shown(tx, id, false)?;
        }
        Ok(())
    }

    pub async fn show(&self, web: &Web, workspaces: Vec<WorkspaceId>) -> Result<Showing> {
        let showing = Showing { viewers: self.clone(), web: web.clone(), workspaces };
        for id in &showing.workspaces {
            *self.count.lock().unwrap_or_else(PoisonError::into_inner).entry(*id).or_default() += 1;
        }
        self.tell(web, showing.workspaces.clone()).await?;
        Ok(showing)
    }

    /// Reads the count inside the transaction, so the last one to do this is right, whatever the order.
    async fn tell(&self, web: &Web, workspaces: Vec<WorkspaceId>) -> Result<()> {
        let count = Arc::clone(&self.count);
        let tell = move |tx: &mut Tx<'_>| {
            for id in workspaces {
                if workspaces_store::workspace(tx.connection(), id)?.is_none() {
                    return Err(Error::not_found("workspace_not_found", "There is no such workspace."));
                }
                let shown = count.lock().unwrap_or_else(PoisonError::into_inner).contains_key(&id);
                set_shown(tx, id, shown)?;
            }
            Ok(())
        };
        web.store.write(tell).await
    }
}

impl Drop for Showing {
    fn drop(&mut self) {
        let mut count = self.viewers.count.lock().unwrap_or_else(PoisonError::into_inner);
        for id in &self.workspaces {
            if let Some(times) = count.get_mut(id) {
                *times -= 1;
                if *times == 0 {
                    count.remove(id);
                }
            }
        }
        drop(count);
        let (viewers, web, workspaces) =
            (self.viewers.clone(), self.web.clone(), std::mem::take(&mut self.workspaces));
        if workspaces.is_empty() {
            return;
        }
        self.web.tasks.spawn(async move {
            tokio::select! {
                () = sleep(viewers.linger) => {}
                () = web.stop.cancelled() => {}
            }
            // Fails for a workspace that doesn't exist, or when the hub has stopped. Its start clears the list.
            viewers.tell(&web, workspaces).await.ok();
        });
    }
}
