//! Keeps the hub informed about the line of every workspace, also when no agent works in it.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use async_trait::async_trait;
use huxflux_kernel::{Error, Result, WorkspaceId};
use huxflux_protocol::WorkspaceLine;
use huxflux_vcs::{Capability, CurrentLine, VersionControl, Workspace};
use tokio::sync::{Notify, Semaphore, SemaphorePermit};
use tokio_util::task::AbortOnDropHandle;

use crate::{
    runner_buffer::Write,
    runner_commands::{Tools, lock},
    runner_follow::{Subject, follow},
    runner_published::PublishedFrom,
};

const READS_AT_ONCE: usize = 4;

pub(crate) struct Lines {
    tools: Arc<Tools>,
    reads: Arc<Reads>,
    followed: Mutex<HashMap<WorkspaceId, Vec<AbortOnDropHandle<()>>>>,
}

pub(crate) struct Reads(Semaphore);

/// A workspace, and the system that knows about it.
#[derive(Clone)]
pub(crate) struct Followed {
    pub(crate) id: WorkspaceId,
    pub(crate) system: Arc<dyn VersionControl>,
    pub(crate) workspace: Workspace,
}

struct LineOf {
    of: Followed,
    tools: Arc<Tools>,
    reads: Arc<Reads>,
}

impl Reads {
    pub(crate) async fn place(&self) -> Result<SemaphorePermit<'_>> {
        self.0.acquire().await.map_err(Error::internal)
    }
}

impl Lines {
    pub(crate) fn new(tools: Arc<Tools>) -> Self {
        let reads = Arc::new(Reads(Semaphore::new(READS_AT_ONCE)));
        Self { tools, reads, followed: Mutex::default() }
    }

    pub(crate) async fn report(&self, of: Followed) -> Result<()> {
        self.line_of(of).report().await
    }

    /// Replaces an earlier task for the same workspace.
    pub(crate) fn follow(&self, of: Followed) {
        let (id, mut tasks) = (of.id, Vec::new());
        if of.system.can(Capability::Lines) {
            let (line, tools) = (self.line_of(of.clone()), Arc::clone(&self.tools));
            tasks.push(tokio::spawn(
                async move { follow(&line, &tools.setup, Arc::new(Notify::new())).await },
            ));
        }
        if of.system.can(Capability::Publish) {
            let after_turns = self.tools.work.after_turns(&of.workspace.folder);
            let published = PublishedFrom::new(of, Arc::clone(&self.tools), Arc::clone(&self.reads));
            let tools = Arc::clone(&self.tools);
            tasks.push(tokio::spawn(async move { follow(&published, &tools.setup, after_turns).await }));
        }
        lock(&self.followed).insert(id, tasks.into_iter().map(AbortOnDropHandle::new).collect());
    }

    pub(crate) fn forget(&self, id: WorkspaceId) {
        lock(&self.followed).remove(&id);
    }

    fn line_of(&self, of: Followed) -> LineOf {
        LineOf { of, tools: Arc::clone(&self.tools), reads: Arc::clone(&self.reads) }
    }
}

#[async_trait]
impl Subject for LineOf {
    async fn files(&self) -> Result<Vec<PathBuf>> {
        let _place = self.reads.place().await?;
        self.of.system.line_files(&self.of.workspace).await
    }

    async fn report(&self) -> Result<()> {
        let Followed { id, system, workspace } = &self.of;
        let CurrentLine { name, operation } = if system.can(Capability::Lines) {
            let _place = self.reads.place().await?;
            system.current_line(workspace).await?
        } else {
            CurrentLine::default()
        };
        let line = WorkspaceLine { workspace: *id, line: name, operation };
        self.tools.buffer.add(Write::Line(line)).await
    }
}
