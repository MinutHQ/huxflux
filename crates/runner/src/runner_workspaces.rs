use std::{
    collections::HashMap,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use huxflux_kernel::{Error, Result, WorkspaceId};
use huxflux_protocol::{
    CommitWork, CommittedWork, CopyFiles, FindInRepository, FollowChanges, FoundFiles, GatesDone, Merge,
    MergeDone, PrepareWorkspace, ReadChanges, RemoveWorkspace, RenameLine, RepositorySource, Restore,
    RunGates, UpdateWork, UpdatedWork, WorkspacePlace, WorkspacePrepared,
};
use huxflux_vcs::{self as vcs, Capability, Merged, NewWorkspace, Revision, VersionControl, Workspace};
use tokio::fs;

use crate::{
    runner_browse::find_before,
    runner_changes::Changes,
    runner_commands::{Tools, lock},
    runner_commits::Commits,
    runner_files::files_folder,
    runner_gates::Gates,
    runner_lines::{Followed, Lines},
    runner_listings::Listings,
    runner_rescue::fetch_work,
    runner_store::{self, KnownWorkspace},
};

pub(crate) struct Workspaces {
    pub(crate) tools: Arc<Tools>,
    lines: Lines,
    changes: Changes,
    gates: Gates,
    commits: Commits,
    pub(crate) listings: Listings,
    /// Version control tools fail if two of them change one repository at once.
    in_use: Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>,
    pub(crate) changing_lines: tokio::sync::Mutex<()>,
}

impl Tools {
    pub(crate) async fn known(&self, id: WorkspaceId) -> Result<Option<KnownWorkspace>> {
        self.buffer.ask(move |connection| runner_store::workspace(connection, id)).await
    }

    pub(crate) async fn open(&self, id: WorkspaceId) -> Result<Followed> {
        let known = self.known(id).await?.ok_or_else(|| {
            Error::not_found("workspace_missing", "This machine doesn't have the workspace.")
        })?;
        let workspace = Workspace { folder: known.folder, notes: self.notes(id) };
        Ok(Followed { id, system: self.systems.named(&known.system)?, workspace })
    }

    fn notes(&self, id: WorkspaceId) -> PathBuf {
        self.setup.home.join("notes").join(id.to_string())
    }
}

impl Workspaces {
    pub(crate) fn new(tools: Arc<Tools>) -> Self {
        let lines = Lines::new(Arc::clone(&tools));
        let changes = Changes::new(Arc::clone(&tools));
        Self {
            tools,
            lines,
            changes,
            gates: Gates::default(),
            commits: Commits::default(),
            listings: Listings::default(),
            in_use: Mutex::default(),
            changing_lines: tokio::sync::Mutex::default(),
        }
    }

    /// The lines may have changed while the runner was off.
    pub(crate) fn follow_all(&self, known: Vec<(WorkspaceId, KnownWorkspace)>) {
        for (id, KnownWorkspace { system, folder, follows_changes }) in known {
            // Fails if a plugin with this system was removed.
            let Ok(system) = self.tools.systems.named(&system) else { continue };
            let followed = Followed { id, system, workspace: Workspace { folder, notes: self.notes(id) } };
            if follows_changes {
                self.changes.follow(followed.clone());
            }
            self.lines.follow(followed);
        }
    }

    pub(crate) async fn follow_changes(
        &self,
        FollowChanges { workspace: id, follow }: FollowChanges,
    ) -> Result<()> {
        let followed = self.tools.open(id).await?;
        // Saved first. After a crash in between, the hub sends the command again.
        let save = move |connection: &_| runner_store::save_follows_changes(connection, id, follow);
        self.tools.buffer.ask(save).await?;
        if follow {
            self.changes.follow(followed);
        } else {
            self.changes.stop(id);
        }
        Ok(())
    }

    pub(crate) async fn read_changes(&self, ReadChanges { workspace: id }: ReadChanges) -> Result<()> {
        self.changes.read(&self.tools.open(id).await?).await
    }

    /// Repeating it after an interruption finishes the job.
    pub(crate) async fn prepare(&self, prepare: PrepareWorkspace) -> Result<WorkspacePrepared> {
        let PrepareWorkspace { workspace: id, repository, line, base, from, direct, copy, restore } = prepare;
        if let Some(copy) = copy {
            return self.copy(id, copy, repository, line).await;
        }
        if direct {
            let folder = repository.and_then(|source| source.folder).ok_or_else(|| {
                Error::invalid("invalid_direct", "Working directly in a folder needs that folder.")
            })?;
            let workspace = Workspace { folder: folder.into(), notes: self.notes(id) };
            let system = self.tools.systems.detect(&workspace.folder).await?;
            self.remember(id, system.as_ref(), &workspace.folder).await?;
            system.use_folder(&workspace, base.as_deref()).await?;
            return self.ready(id, system, workspace).await;
        }
        let workspace =
            Workspace { folder: self.home("workspaces").join(id.to_string()), notes: self.notes(id) };
        fs::create_dir_all(self.home("workspaces")).await?;
        let repository = if let Some(mut source) = repository {
            source.without_fetch &= from.is_none() && restore.is_none();
            self.repository(source, base.as_deref()).await?
        } else {
            // Copying an empty folder makes the workspace ours, so it is deleted with the worker.
            let empty = self.home("empty");
            fs::create_dir_all(&empty).await?;
            empty
        };
        let in_use = self.lock_for(&repository);
        let _turn = in_use.lock().await;
        let system = self.tools.systems.detect(&repository).await?;
        self.remember(id, system.as_ref(), &workspace.folder).await?;
        if let Some(Restore { was, files }) = restore {
            let (_saved, files) = fetch_work(&self.tools, files).await?;
            let new = NewWorkspace { repository, line, base, from };
            system.bring_back(&workspace, &new, &was, &files).await?;
            return self.ready(id, system, workspace).await;
        }
        let line = match line {
            Some(line) => Some(system.free_line(&repository, &line).await?),
            None => None,
        };
        system.create_workspace(&workspace, &NewWorkspace { repository, line, base, from }).await?;
        self.ready(id, system, workspace).await
    }

    async fn copy(
        &self,
        id: WorkspaceId,
        CopyFiles { workspace: from, saved }: CopyFiles,
        repository: Option<RepositorySource>,
        line: Option<String>,
    ) -> Result<WorkspacePrepared> {
        let Followed { system, workspace: from, .. } = self.tools.open(from).await?;
        let saved = if let Some(saved) = saved {
            saved
        } else {
            // Under a name of its own, so that repeating this doesn't take newer files.
            system.save(&from, &id.to_string()).await?;
            id.to_string()
        };
        let workspace =
            Workspace { folder: self.home("workspaces").join(id.to_string()), notes: self.notes(id) };
        fs::create_dir_all(self.home("workspaces")).await?;
        let in_use = match &repository {
            Some(source) => self.lock_for(&self.place(source).await?),
            None => return Err(system.missing(Capability::Save)),
        };
        let _turn = in_use.lock().await;
        self.remember(id, system.as_ref(), &workspace.folder).await?;
        system.copy_workspace(&from, &saved, &workspace, line.as_deref()).await?;
        self.ready(id, system, workspace).await
    }

    async fn ready(
        &self,
        id: WorkspaceId,
        system: Arc<dyn VersionControl>,
        workspace: Workspace,
    ) -> Result<WorkspacePrepared> {
        let folder = workspace.folder.to_string_lossy().into_owned();
        // Before the reply, so that nobody sees a workspace that is ready but on the wrong line.
        let followed = Followed { id, system, workspace };
        self.lines.report(followed.clone()).await?;
        self.lines.follow(followed);
        Ok(WorkspacePrepared { folder })
    }

    pub(crate) async fn remove(&self, remove: RemoveWorkspace) -> Result<()> {
        let id = remove.workspace;
        let Some(KnownWorkspace { system, folder, .. }) = self.tools.known(id).await? else { return Ok(()) };
        self.gates.stop(id);
        self.commits.stop(id);
        let workspace = Workspace { folder, notes: self.notes(id) };
        self.tools.systems.named(&system)?.remove_workspace(&workspace, remove.discard_changes).await?;
        for folder in [files_folder(&self.tools.setup.home, id), self.home("private").join(id.to_string())] {
            match fs::remove_dir_all(folder).await {
                Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
                _ => {}
            }
        }
        self.tools.buffer.ask(move |connection| runner_store::forget_workspace(connection, id)).await?;
        self.lines.forget(id);
        self.tools.work.forget(&workspace.folder);
        self.changes.stop(id);
        Ok(())
    }

    pub(crate) async fn rename_line(&self, RenameLine { workspace: id, line }: RenameLine) -> Result<()> {
        let followed = self.tools.open(id).await?;
        let _turn = self.changing_lines.lock().await;
        if followed.system.can(Capability::Lines)
            && followed.system.rename_line(&followed.workspace, &line).await?.is_some()
        {
            self.lines.report(followed).await?;
        }
        Ok(())
    }

    pub(crate) async fn merge(&self, merge: Merge) -> Result<MergeDone> {
        let Merge { workspace: id, revision, into, start, message } = merge;
        let Followed { system, workspace, .. } = self.tools.open(id).await?;
        // One for all repositories, because this is quick and a workspace doesn't say which one it is from.
        let _turn = self.changing_lines.lock().await;
        let merge = vcs::Merge { revision: revision.map(Revision), into, start, message };
        Ok(match system.merge(&workspace, &merge).await? {
            Merged::Done { work, result } => MergeDone::Merged { work: work.0, revision: result.0 },
            Merged::Conflicts(paths) => MergeDone::Conflicts { paths },
        })
    }

    pub(crate) async fn update(&self, UpdateWork { workspace: id, with }: UpdateWork) -> Result<UpdatedWork> {
        let Followed { system, workspace, .. } = self.tools.open(id).await?;
        let in_use = self.lock_for(&system.repository(&workspace).await?);
        let _turn = in_use.lock().await;
        system.update(&workspace, with).await
    }

    pub(crate) async fn run_gates(&self, run: RunGates) -> Result<GatesDone> {
        self.gates.run(&self.tools, &self.tools.open(run.workspace).await?, &run.gates, &run.limits).await
    }

    pub(crate) async fn commit(&self, work: CommitWork) -> Result<CommittedWork> {
        self.commits.commit(&self.tools, &self.tools.open(work.workspace).await?, work).await
    }

    pub(crate) fn stop_checks(&self, WorkspacePlace { workspace }: WorkspacePlace) {
        self.commits.stop(workspace);
    }

    /// Saved first, so that what an interrupted attempt left can be removed.
    async fn remember(&self, id: WorkspaceId, system: &dyn VersionControl, folder: &Path) -> Result<()> {
        let known = KnownWorkspace {
            system: system.describe().name.into(),
            folder: folder.into(),
            follows_changes: false,
        };
        self.tools.buffer.ask(move |connection| runner_store::save_workspace(connection, id, &known)).await
    }

    /// The user's own copy if there is one, or else ours.
    async fn repository(&self, source: RepositorySource, base: Option<&str>) -> Result<PathBuf> {
        let folder = self.place(&source).await?;
        if source.without_fetch && self.has(&folder, base).await? {
            return Ok(folder);
        }
        if source.folder.is_some_and(|own| Path::new(&own) == folder) {
            let system = self.tools.systems.detect(&folder).await?;
            if system.can(Capability::Download) {
                let in_use = self.lock_for(&folder);
                let _turn = in_use.lock().await;
                // Without a connection, work starts from what is here.
                system.fetch(&folder, base).await.ok();
            }
            return Ok(folder);
        }
        let url = source.url.ok_or_else(|| {
            Error::invalid("invalid_repository", "The repository has no address and no folder.")
        })?;
        self.download(&folder, &url, base).await
    }

    /// Whether work can start from `base` with what is here.
    async fn has(&self, folder: &Path, base: Option<&str>) -> Result<bool> {
        if !fs::try_exists(folder).await? {
            return Ok(false);
        }
        let system = self.tools.systems.detect(folder).await?;
        Ok(system.repository_files(folder, base, 1).await.is_ok())
    }

    /// Where it is, or will be once it is downloaded.
    pub(crate) async fn place(&self, source: &RepositorySource) -> Result<PathBuf> {
        if let Some(folder) = source.folder.as_ref().map(PathBuf::from)
            && (source.url.is_none() || fs::try_exists(&folder).await?)
        {
            return Ok(folder);
        }
        Ok(self.home("repositories").join(source.id.to_string()))
    }

    /// Which files a workspace would begin with. Downloads nothing, because the user is typing.
    pub(crate) async fn find_before(&self, find: FindInRepository) -> Result<FoundFiles> {
        let FindInRepository { repository, base, search } = find;
        let folder = self.place(&repository).await?;
        if !fs::try_exists(&folder).await? {
            return Err(no_copy());
        }
        let system = self.tools.systems.detect(&folder).await?;
        find_before(&self.listings, system.as_ref(), &folder, base.as_deref(), search).await
    }

    async fn download(&self, folder: &Path, url: &str, base: Option<&str>) -> Result<PathBuf> {
        let in_use = self.lock_for(folder);
        let _turn = in_use.lock().await;
        if fs::try_exists(folder).await? {
            self.tools.systems.detect(folder).await?.fetch(folder, base).await?;
        } else {
            self.tools.systems.download(url, folder).await?;
        }
        Ok(folder.into())
    }

    pub(crate) fn lock_for(&self, repository: &Path) -> Arc<tokio::sync::Mutex<()>> {
        Arc::clone(lock(&self.in_use).entry(repository.into()).or_default())
    }

    fn home(&self, name: &str) -> PathBuf {
        self.tools.setup.home.join(name)
    }

    fn notes(&self, id: WorkspaceId) -> PathBuf {
        self.tools.notes(id)
    }
}

pub(crate) fn no_copy() -> Error {
    let text = "This machine has no copy of the repository yet. It gets one with the first message.";
    Error::not_found("no_copy_on_machine", text)
}
