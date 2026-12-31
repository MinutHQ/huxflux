use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use async_trait::async_trait;
use huxflux_kernel::{Error, Result};
use tokio::{fs, task::spawn_blocking, time::timeout};

use crate::{
    Change, Description, Moment, NewWorkspace, Revision, State, Unsaved, VersionControl, Workspace,
    vcs_tree::{compare, copy, files, fingerprint, pack, unpack},
};

/// A folder without version control. A copy made at the start is what changes are compared with.
pub struct PlainFolder;

const START: &str = "start";
const LIMIT: Duration = Duration::from_mins(5);

#[async_trait]
impl VersionControl for PlainFolder {
    fn describe(&self) -> Description {
        Description { name: "folder", title: "Plain folder", line_word: None, capabilities: &[] }
    }

    async fn detect(&self, folder: &Path) -> Result<bool> {
        Ok(fs::metadata(folder).await.is_ok_and(|found| found.is_dir()))
    }

    async fn create_workspace(&self, workspace: &Workspace, new: &NewWorkspace) -> Result<()> {
        if new.base.is_some() {
            return Err(Error::conflict(
                "not_supported",
                "A plain folder has only one version to start from.",
            ));
        }
        if fs::try_exists(ready(workspace)).await? {
            return Ok(());
        }
        if !self.detect(&new.repository).await? {
            let text = format!("There is no folder at {}.", new.repository.display());
            return Err(Error::not_found("repository_missing", text));
        }
        if fs::try_exists(own(workspace)).await? {
            // What an interrupted attempt left behind.
            remove(&workspace.folder).await?;
            remove(&start(workspace)).await?;
        } else if fs::try_exists(&workspace.folder).await? {
            return Err(Error::conflict("folder_exists", "There already is a folder at this place."));
        }
        fs::create_dir_all(&workspace.notes).await?;
        fs::write(own(workspace), "").await?;
        let (from, start, folder) = (new.repository.clone(), start(workspace), workspace.folder.clone());
        blocking(move || copy(&from, &start).and_then(|()| copy(&start, &folder))).await?;
        fs::write(ready(workspace), "").await?;
        Ok(())
    }

    async fn use_folder(&self, workspace: &Workspace, _base: Option<&str>) -> Result<()> {
        if fs::try_exists(ready(workspace)).await? {
            return Ok(());
        }
        if !self.detect(&workspace.folder).await? {
            let text = format!("There is no folder at {}.", workspace.folder.display());
            return Err(Error::not_found("repository_missing", text));
        }
        remove(&start(workspace)).await?;
        let (folder, start) = (workspace.folder.clone(), start(workspace));
        blocking(move || copy(&folder, &start)).await?;
        fs::write(ready(workspace), "").await?;
        Ok(())
    }

    async fn remove_workspace(&self, workspace: &Workspace, discard_changes: bool) -> Result<()> {
        if !fs::try_exists(own(workspace)).await? {
            return remove(&workspace.notes).await;
        }
        let is_there = fs::try_exists(&workspace.folder).await? && fs::try_exists(ready(workspace)).await?;
        if is_there && !discard_changes && !self.state(workspace).await?.clean {
            return Err(Error::conflict("unsaved_changes", "The folder has changes that would be lost."));
        }
        remove(&workspace.folder).await?;
        remove(&workspace.notes).await
    }

    async fn state(&self, workspace: &Workspace) -> Result<State> {
        let start = Revision(START.into());
        let clean = self.changes(workspace, &start, None).await?.is_empty();
        Ok(State { revision: start.clone(), base: start, clean })
    }

    async fn changes(
        &self,
        workspace: &Workspace,
        base: &Revision,
        paths: Option<&[String]>,
    ) -> Result<Vec<Change>> {
        if base.0 != START {
            return Err(Error::not_found("unknown_revision", "A plain folder keeps only its first version."));
        }
        if !fs::try_exists(&workspace.folder).await? {
            return Err(Error::not_found("workspace_missing", "The workspace's folder is gone."));
        }
        let (start, folder, paths) =
            (start(workspace), workspace.folder.clone(), paths.map(<[String]>::to_vec));
        blocking(move || compare(&start, &folder, paths.as_deref())).await
    }

    async fn unsaved(&self, workspace: &Workspace) -> Result<Unsaved> {
        if self.state(workspace).await?.clean {
            return Ok(Unsaved::default());
        }
        let folder = workspace.folder.clone();
        let piece = Revision(blocking(move || fingerprint(&folder)).await?);
        let now = Some(Moment { revision: START.into(), files: piece.0.clone() });
        Ok(Unsaved { pieces: vec![piece], left_out: Vec::new(), now })
    }

    async fn pack(&self, workspace: &Workspace, _unsaved: &Unsaved, file: &Path) -> Result<&'static str> {
        let (folder, file) = (workspace.folder.clone(), file.to_owned());
        blocking(move || pack(&folder, &file)).await?;
        Ok("tar.gz")
    }

    async fn bring_back(
        &self,
        workspace: &Workspace,
        new: &NewWorkspace,
        was: &Moment,
        files: &[PathBuf],
    ) -> Result<()> {
        if fs::try_exists(ready(workspace)).await? && fs::try_exists(&workspace.folder).await? {
            let folder = workspace.folder.clone();
            if blocking(move || fingerprint(&folder)).await? == was.files {
                return Ok(());
            }
            self.remove_workspace(workspace, true).await?;
        }
        let missing = || Error::not_found("saved_work_missing", "The saved files are gone.");
        let file = files.first().ok_or_else(missing)?.clone();
        self.create_workspace(workspace, new).await?;
        remove(&workspace.folder).await?;
        let folder = workspace.folder.clone();
        let unpacked = blocking(move || unpack(&file, &folder)).await;
        if unpacked.is_err() {
            self.remove_workspace(workspace, true).await?;
        }
        unpacked
    }

    async fn files(&self, workspace: &Workspace, most: usize) -> Result<Vec<String>> {
        let folder = workspace.folder.clone();
        if !fs::try_exists(&folder).await? {
            return Err(Error::not_found("workspace_missing", "The workspace's folder is gone."));
        }
        blocking(move || Ok(files(&folder, most))).await
    }

    async fn repository_files(
        &self,
        repository: &Path,
        _base: Option<&str>,
        most: usize,
    ) -> Result<Vec<String>> {
        let folder = repository.to_owned();
        blocking(move || Ok(files(&folder, most))).await
    }
}

fn start(workspace: &Workspace) -> PathBuf {
    workspace.notes.join(START)
}

/// Only with this may the folder be deleted. Without it, the folder is the user's.
fn own(workspace: &Workspace) -> PathBuf {
    workspace.notes.join("own")
}

fn ready(workspace: &Workspace) -> PathBuf {
    workspace.notes.join("ready")
}

async fn remove(folder: &Path) -> Result<()> {
    match fs::remove_dir_all(folder).await {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> io::Result<T> + Send + 'static) -> Result<T> {
    let done = timeout(LIMIT, spawn_blocking(work)).await;
    let done =
        done.map_err(|_| Error::conflict("took_too_long", "The folder is too large to copy or compare."))?;
    Ok(done??)
}
