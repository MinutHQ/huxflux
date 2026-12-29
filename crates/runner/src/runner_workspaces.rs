use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use huxflux_git::Git;
use huxflux_kernel::{Error, RepositoryId, Result, WorkspaceId};
use huxflux_protocol::{PrepareWorkspace, RemoveWorkspace, RepositorySource, WorkspacePrepared};
use huxflux_vcs::{Capability, NewWorkspace, PlainFolder, Systems, VersionControl, Workspace};
use tokio::fs;

use crate::{
    runner_commands::{Tools, lock},
    runner_store::{self, KnownWorkspace},
};

pub(crate) struct Workspaces {
    tools: Arc<Tools>,
    systems: Systems,
    /// Version control tools fail if two of them change one repository at once.
    in_use: Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>,
}

impl Workspaces {
    pub(crate) fn new(tools: Arc<Tools>) -> Self {
        let systems = Systems::new(vec![Arc::new(Git), Arc::new(PlainFolder)]);
        Self { tools, systems, in_use: Mutex::default() }
    }

    /// Repeating it after an interruption finishes the job.
    pub(crate) async fn prepare(&self, prepare: PrepareWorkspace) -> Result<WorkspacePrepared> {
        let PrepareWorkspace { workspace: id, repository, line, base, direct } = prepare;
        if direct {
            let folder = repository.and_then(|source| source.folder).ok_or_else(|| {
                Error::invalid("invalid_direct", "Working directly in a folder needs that folder.")
            })?;
            let workspace = Workspace { folder: folder.into(), notes: self.notes(id) };
            let system = self.systems.detect(&workspace.folder).await?;
            self.remember(id, system.as_ref(), &workspace.folder).await?;
            system.use_folder(&workspace).await?;
            return describe(system.as_ref(), &workspace).await;
        }
        let workspace =
            Workspace { folder: self.home("workspaces").join(id.to_string()), notes: self.notes(id) };
        fs::create_dir_all(self.home("workspaces")).await?;
        let repository = if let Some(source) = repository {
            self.repository(source).await?
        } else {
            // Copying an empty folder makes the workspace ours, so it is deleted with the worker.
            let empty = self.home("empty");
            fs::create_dir_all(&empty).await?;
            empty
        };
        let in_use = self.lock_for(&repository);
        let _turn = in_use.lock().await;
        let system = self.systems.detect(&repository).await?;
        self.remember(id, system.as_ref(), &workspace.folder).await?;
        system.create_workspace(&workspace, &NewWorkspace { repository, line, base }).await?;
        describe(system.as_ref(), &workspace).await
    }

    pub(crate) async fn remove(&self, remove: RemoveWorkspace) -> Result<()> {
        let id = remove.workspace;
        let Some(KnownWorkspace { system, folder }) = self.known(id).await? else { return Ok(()) };
        let workspace = Workspace { folder, notes: self.notes(id) };
        self.systems.named(&system)?.remove_workspace(&workspace, remove.discard_changes).await?;
        self.tools.buffer.ask(move |connection| runner_store::forget_workspace(connection, id)).await
    }

    pub(crate) async fn known(&self, id: WorkspaceId) -> Result<Option<KnownWorkspace>> {
        self.tools.buffer.ask(move |connection| runner_store::workspace(connection, id)).await
    }

    /// Saved first, so that what an interrupted attempt left can be removed.
    async fn remember(&self, id: WorkspaceId, system: &dyn VersionControl, folder: &Path) -> Result<()> {
        let known = KnownWorkspace { system: system.describe().name.into(), folder: folder.into() };
        self.tools.buffer.ask(move |connection| runner_store::save_workspace(connection, id, &known)).await
    }

    /// The user's own copy if there is one, or else ours.
    async fn repository(&self, source: RepositorySource) -> Result<PathBuf> {
        if let Some(folder) = source.folder.map(PathBuf::from)
            && (source.url.is_none() || fs::try_exists(&folder).await?)
        {
            let system = self.systems.detect(&folder).await?;
            if system.can(Capability::Download) {
                let in_use = self.lock_for(&folder);
                let _turn = in_use.lock().await;
                // Without a connection, work starts from what is here.
                system.fetch(&folder).await.ok();
            }
            return Ok(folder);
        }
        let url = source.url.ok_or_else(|| {
            Error::invalid("invalid_repository", "The repository has no address and no folder.")
        })?;
        self.download(source.id, &url).await
    }

    async fn download(&self, id: RepositoryId, url: &str) -> Result<PathBuf> {
        let folder = self.home("repositories").join(id.to_string());
        let in_use = self.lock_for(&folder);
        let _turn = in_use.lock().await;
        if fs::try_exists(&folder).await? {
            self.systems.detect(&folder).await?.fetch(&folder).await?;
        } else {
            self.systems.download(url, &folder).await?;
        }
        Ok(folder)
    }

    fn lock_for(&self, repository: &Path) -> Arc<tokio::sync::Mutex<()>> {
        Arc::clone(lock(&self.in_use).entry(repository.into()).or_default())
    }

    fn home(&self, name: &str) -> PathBuf {
        self.tools.setup.home.join(name)
    }

    fn notes(&self, id: WorkspaceId) -> PathBuf {
        self.home("notes").join(id.to_string())
    }
}

async fn describe(system: &dyn VersionControl, workspace: &Workspace) -> Result<WorkspacePrepared> {
    let line = if system.can(Capability::Lines) { system.state(workspace).await?.line } else { None };
    Ok(WorkspacePrepared { folder: workspace.folder.to_string_lossy().into_owned(), line })
}
