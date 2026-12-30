//! Tells the hub what was sent from a workspace to where others see it, whichever program sent it.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use async_trait::async_trait;
use huxflux_kernel::Result;
use huxflux_protocol::{Published, WorkspacePublished};
use huxflux_vcs::{Beginning, Workspace};

use crate::{
    runner_buffer::Write,
    runner_commands::Tools,
    runner_follow::Subject,
    runner_lines::{Followed, Reads},
    runner_store,
};

pub(crate) struct PublishedFrom {
    of: Followed,
    tools: Arc<Tools>,
    reads: Arc<Reads>,
}

impl PublishedFrom {
    pub(crate) fn new(of: Followed, tools: Arc<Tools>, reads: Arc<Reads>) -> Self {
        Self { of, tools, reads }
    }

    /// Other folders that this agent made. Each works like a workspace of its own.
    async fn extra(&self) -> Result<Vec<Workspace>> {
        let id = self.of.id;
        let folders =
            self.tools.buffer.ask(move |connection| runner_store::extra_folders(connection, id)).await?;
        let notes = &self.of.workspace.notes;
        Ok(folders.into_iter().map(|folder| Workspace { folder, notes: notes.clone() }).collect())
    }

    /// Nothing says who made a folder. It is this agent's if it was made during one of its turns, and either started
    /// from its work or while no other agent was working in this repository.
    async fn claim(&self) -> Result<()> {
        let Followed { id, system, workspace } = &self.of;
        let others = system.other_folders(workspace).await?;
        let known = self.tools.buffer.ask(runner_store::known_folders).await?;
        for folder in others.iter().filter(|folder| !known.contains(*folder)) {
            let Some(Beginning { at_ms, from_here }) = system.beginning(workspace, folder).await? else {
                continue;
            };
            let was_busy = |folder: &Path| self.tools.work.was_busy(folder, at_ms);
            let is_ours =
                was_busy(&workspace.folder) && (from_here || !others.iter().any(|other| was_busy(other)));
            if is_ours {
                let (id, folder) = (*id, folder.clone());
                self.tools
                    .buffer
                    .ask(move |connection| runner_store::add_extra_folder(connection, id, &folder))
                    .await?;
            }
        }
        Ok(())
    }
}

#[async_trait]
impl Subject for PublishedFrom {
    async fn files(&self) -> Result<Vec<PathBuf>> {
        let system = &self.of.system;
        let _place = self.reads.place().await?;
        // Here, so that a new folder is watched from the start.
        self.claim().await?;
        let mut files = Vec::new();
        // The line too, because its name says which files show that it was published.
        for place in self.extra().await?.iter().chain([&self.of.workspace]) {
            files.extend(system.line_files(place).await?);
            files.extend(system.published_files(place).await?);
        }
        Ok(files)
    }

    async fn report(&self) -> Result<()> {
        let Followed { id, system, workspace } = &self.of;
        let _place = self.reads.place().await?;
        let mut all = WorkspacePublished { workspace: *id, other_lines: Vec::new(), published: Vec::new() };
        add(&mut all.published, system.published(workspace).await?);
        for extra in self.extra().await? {
            let read = async { Ok((system.current_line(&extra).await?, system.published(&extra).await?)) };
            match read.await {
                Ok((line, published)) => {
                    all.other_lines.extend(line.name);
                    add(&mut all.published, published);
                }
                Err(error) if is_gone(&error) => {
                    let forget =
                        move |connection: &_| runner_store::forget_extra_folder(connection, &extra.folder);
                    self.tools.buffer.ask(forget).await?;
                }
                Err(error) => return Err(error),
            }
        }
        self.tools.buffer.add(Write::Published(all)).await
    }
}

fn is_gone(error: &huxflux_kernel::Error) -> bool {
    error.code() == "workspace_missing"
}

/// Two folders can send work to the same line.
fn add(all: &mut Vec<Published>, more: Vec<huxflux_vcs::Published>) {
    for huxflux_vcs::Published { address, line, revisions } in more {
        let commits = revisions.into_iter().map(|revision| revision.0);
        match all.iter_mut().find(|known| known.address == address && known.line == line) {
            Some(known) => {
                let new: Vec<_> = commits.filter(|commit| !known.commits.contains(commit)).collect();
                known.commits.extend(new);
            }
            None => all.push(Published { address, line, commits: commits.collect() }),
        }
    }
}
