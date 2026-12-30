//! Keeps the hub informed about the line of every workspace, also when no agent works in it.

use std::{
    collections::HashMap,
    future::pending,
    sync::{Arc, Mutex},
    time::Duration,
};

use huxflux_kernel::{Error, Result, WorkspaceId};
use huxflux_protocol::WorkspaceLine;
use huxflux_vcs::{Capability, CurrentLine, VersionControl, Workspace};
use huxflux_watcher::Watch;
use tokio::{
    sync::Semaphore,
    time::{sleep, timeout},
};
use tokio_util::task::AbortOnDropHandle;

use crate::{
    runner_buffer::Write,
    runner_commands::{Tools, lock},
};

/// One operation often changes several files, and a rebase changes one of them for every commit.
const PAUSE: Duration = Duration::from_millis(50);
/// When reading failed, or this machine can't watch files.
const AGAIN: Duration = Duration::from_secs(5);
const READS_AT_ONCE: usize = 4;

pub(crate) struct Lines {
    reader: Arc<Reader>,
    followed: Mutex<HashMap<WorkspaceId, AbortOnDropHandle<()>>>,
}

struct Reader {
    tools: Arc<Tools>,
    reads: Semaphore,
}

impl Lines {
    pub(crate) fn new(tools: Arc<Tools>) -> Self {
        let reader = Reader { tools, reads: Semaphore::new(READS_AT_ONCE) };
        Self { reader: Arc::new(reader), followed: Mutex::default() }
    }

    pub(crate) async fn report(
        &self,
        id: WorkspaceId,
        system: &dyn VersionControl,
        workspace: &Workspace,
    ) -> Result<()> {
        self.reader.report(id, system, workspace).await
    }

    /// Replaces an earlier task for the same workspace.
    pub(crate) fn follow(&self, id: WorkspaceId, system: Arc<dyn VersionControl>, workspace: Workspace) {
        if !system.can(Capability::Lines) {
            return;
        }
        let reader = Arc::clone(&self.reader);
        let task = tokio::spawn(async move { reader.follow(id, system.as_ref(), &workspace).await });
        lock(&self.followed).insert(id, AbortOnDropHandle::new(task));
    }

    pub(crate) fn forget(&self, id: WorkspaceId) {
        lock(&self.followed).remove(&id);
    }
}

impl Reader {
    async fn follow(&self, id: WorkspaceId, system: &dyn VersionControl, workspace: &Workspace) {
        let mut watch = None;
        loop {
            // Watched before it is read, so that no change falls between the two.
            let watched = self.watch(system, workspace).await;
            let can_wait = watched.is_ok();
            // The old watch is dropped only now, so that folders which both need stay watched.
            watch = watched.ok().or(watch);
            let read = self.report(id, system, workspace).await;
            // A workspace that is gone keeps its last line. The watch tells if it comes back.
            let is_settled = read.is_ok() || read.is_err_and(|error| error.code() == "workspace_missing");
            if can_wait && is_settled {
                changed(watch.as_ref()).await;
            } else {
                // Whether it was the time or a change makes no difference.
                timeout(AGAIN, changed(watch.as_ref())).await.ok();
            }
            sleep(PAUSE).await;
        }
    }

    async fn watch(&self, system: &dyn VersionControl, workspace: &Workspace) -> Result<Watch> {
        let files = {
            let _place = self.reads.acquire().await.map_err(Error::internal)?;
            system.line_files(workspace).await?
        };
        self.tools.setup.watcher.watch(files).await
    }

    async fn report(
        &self,
        id: WorkspaceId,
        system: &dyn VersionControl,
        workspace: &Workspace,
    ) -> Result<()> {
        let CurrentLine { name, operation } = if system.can(Capability::Lines) {
            let _place = self.reads.acquire().await.map_err(Error::internal)?;
            system.current_line(workspace).await?
        } else {
            CurrentLine::default()
        };
        let line = WorkspaceLine { workspace: id, line: name, operation };
        self.tools.buffer.add(Write::Line(line)).await
    }
}

async fn changed(watch: Option<&Watch>) {
    match watch {
        Some(watch) => watch.changed().await,
        None => pending().await,
    }
}
