use std::{
    io,
    path::{Path, PathBuf},
};

use async_trait::async_trait;
use huxflux_kernel::{Error, Result};
use huxflux_vcs::{
    AgentAccess, Beginning, Capability, Change, CurrentLine, Description, Home, Merge, Merged, Moment,
    NewWorkspace, Published, RepositoryLine, Revision, State, Unsaved, UpdateWith, UpdatedWork,
    VersionControl, Workspace,
};
use tokio::fs;

use crate::{
    git_access::agent_access,
    git_branches::{branches, branches_at},
    git_changes::changes,
    git_checks::checks,
    git_command::{LOCAL, NETWORK, ask, git},
    git_home::home,
    git_ignored::{change_files, files, ignored},
    git_line::{current_line, line_files},
    git_merge::merge,
    git_names::{free_line, rename_line},
    git_published::{beginning, other_folders, published, published_files},
    git_rescue::{bring_back, pack, unsaved},
    git_saves::{restore, save},
    git_send::{commit_staged, prepare, push},
    git_starts::files_at_start,
    git_update::update,
    git_workspace::{self, copy, create, remove, since_s, state, use_folder},
};

pub struct Git;

#[async_trait]
impl VersionControl for Git {
    fn describe(&self) -> Description {
        Description {
            name: "git",
            title: "Git",
            line_word: Some("branch"),
            capabilities: &[
                Capability::Lines,
                Capability::Download,
                Capability::Commit,
                Capability::Publish,
                Capability::Merge,
                Capability::Update,
                Capability::Save,
            ],
        }
    }

    async fn detect(&self, folder: &Path) -> Result<bool> {
        Ok(fs::try_exists(folder.join(".git")).await?)
    }

    async fn download(&self, url: &str, folder: &Path) -> Result<()> {
        let (Some(parent), Some(name)) = (folder.parent(), folder.file_name()) else {
            return Err(Error::invalid("invalid_folder", "Choose a folder to download to."));
        };
        fs::create_dir_all(parent).await?;
        // Moved into place when it is complete, so half a copy is never used.
        let unfinished = parent.join(format!("{}.unfinished", name.to_string_lossy()));
        delete(&unfinished).await?;
        let target = unfinished.to_string_lossy();
        let answer = ask(parent, &["clone", "--no-checkout", "--quiet", "--", url, &target], NETWORK).await?;
        if !answer.succeeded {
            return Err(unreachable(&answer.problem));
        }
        fs::rename(&unfinished, folder).await?;
        Ok(())
    }

    async fn fetch(&self, repository: &Path, base: Option<&str>) -> Result<()> {
        let remotes = git(repository, &["remote"], LOCAL).await?.text();
        let is_from = |remote: &str| base?.strip_prefix(remote)?.strip_prefix('/');
        let needed = remotes.lines().filter(|remote| *remote == "origin" || is_from(remote).is_some());
        let mut arguments = vec!["fetch", "--quiet", "--prune", "--multiple"];
        let options = arguments.len();
        arguments.extend(needed);
        if arguments.len() == options {
            return Ok(());
        }
        let answer = ask(repository, &arguments, NETWORK).await?;
        if answer.succeeded { Ok(()) } else { Err(unreachable(&answer.problem)) }
    }

    async fn create_workspace(&self, workspace: &Workspace, new: &NewWorkspace) -> Result<()> {
        if !self.detect(&new.repository).await? {
            let text = format!("There is no Git repository at {}.", new.repository.display());
            return Err(Error::not_found("repository_missing", text));
        }
        create(workspace, new).await
    }

    async fn use_folder(&self, workspace: &Workspace, base: Option<&str>) -> Result<()> {
        if !self.detect(&workspace.folder).await? {
            let text = format!("There is no Git repository at {}.", workspace.folder.display());
            return Err(Error::not_found("repository_missing", text));
        }
        use_folder(workspace, base).await
    }

    async fn remove_workspace(&self, workspace: &Workspace, discard_changes: bool) -> Result<()> {
        remove(workspace, discard_changes).await
    }

    async fn state(&self, workspace: &Workspace) -> Result<State> {
        self.check(workspace).await?;
        state(workspace).await
    }

    async fn current_line(&self, workspace: &Workspace) -> Result<CurrentLine> {
        self.check(workspace).await?;
        current_line(&workspace.folder).await
    }

    async fn free_line(&self, repository: &Path, wanted: &str) -> Result<String> {
        free_line(repository, wanted).await
    }

    async fn rename_line(&self, workspace: &Workspace, wanted: &str) -> Result<Option<String>> {
        self.check(workspace).await?;
        rename_line(workspace, wanted).await
    }

    async fn line_files(&self, workspace: &Workspace) -> Result<Vec<PathBuf>> {
        if self.detect(&workspace.folder).await? {
            line_files(&workspace.folder).await
        } else {
            Ok(vec![workspace.folder.join(".git")])
        }
    }

    async fn merge(&self, workspace: &Workspace, new: &Merge) -> Result<Merged> {
        self.check(workspace).await?;
        merge(workspace, new).await
    }

    async fn update(&self, workspace: &Workspace, with: UpdateWith) -> Result<UpdatedWork> {
        self.check(workspace).await?;
        update(self, workspace, with).await
    }

    async fn repository(&self, workspace: &Workspace) -> Result<PathBuf> {
        git_workspace::repository(workspace).await
    }

    async fn save(&self, workspace: &Workspace, name: &str) -> Result<()> {
        self.check(workspace).await?;
        save(workspace, name).await
    }

    async fn unsaved(&self, workspace: &Workspace) -> Result<Unsaved> {
        self.check(workspace).await?;
        unsaved(workspace).await
    }

    async fn pack(&self, workspace: &Workspace, unsaved: &Unsaved, file: &Path) -> Result<&'static str> {
        self.check(workspace).await?;
        pack(workspace, unsaved, file).await
    }

    async fn bring_back(
        &self,
        workspace: &Workspace,
        new: &NewWorkspace,
        was: &Moment,
        files: &[PathBuf],
    ) -> Result<()> {
        bring_back(workspace, new, was, files).await
    }

    async fn restore(&self, workspace: &Workspace, saved: &str, keep_as: &str) -> Result<()> {
        self.check(workspace).await?;
        restore(workspace, saved, keep_as).await
    }

    async fn copy_workspace(
        &self,
        from: &Workspace,
        saved: &str,
        workspace: &Workspace,
        line: Option<&str>,
    ) -> Result<()> {
        copy(from, saved, workspace, line).await
    }

    async fn prepare_commit(&self, workspace: &Workspace) -> Result<Option<String>> {
        self.check(workspace).await?;
        prepare(&workspace.folder).await?;
        checks(&workspace.folder).await
    }

    async fn commit_prepared(&self, workspace: &Workspace, message: &str) -> Result<Revision> {
        self.check(workspace).await?;
        commit_staged(&workspace.folder, message).await
    }

    async fn publish(&self, workspace: &Workspace) -> Result<Published> {
        self.check(workspace).await?;
        push(workspace).await
    }

    async fn published(&self, workspace: &Workspace) -> Result<Vec<Published>> {
        self.check(workspace).await?;
        published(&workspace.folder, since_s(workspace).await?).await
    }

    async fn published_files(&self, workspace: &Workspace) -> Result<Vec<PathBuf>> {
        if self.detect(&workspace.folder).await? {
            published_files(&workspace.folder, since_s(workspace).await?).await
        } else {
            Ok(Vec::new())
        }
    }

    async fn other_folders(&self, workspace: &Workspace) -> Result<Vec<PathBuf>> {
        self.check(workspace).await?;
        other_folders(&workspace.folder).await
    }

    async fn beginning(&self, workspace: &Workspace, folder: &Path) -> Result<Option<Beginning>> {
        self.check(workspace).await?;
        if !self.detect(folder).await? {
            return Ok(None);
        }
        beginning(&workspace.folder, since_s(workspace).await?, folder).await
    }

    async fn changes(
        &self,
        workspace: &Workspace,
        base: &Revision,
        paths: Option<&[String]>,
    ) -> Result<Vec<Change>> {
        self.check(workspace).await?;
        if base.0.is_empty() || !base.0.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(Error::invalid("unknown_revision", "This is not a Git commit."));
        }
        changes(&workspace.folder, &base.0, paths).await
    }

    async fn ignored(&self, workspace: &Workspace, folders: &[String]) -> Result<Vec<String>> {
        self.check(workspace).await?;
        ignored(&workspace.folder, folders).await
    }

    async fn files(&self, workspace: &Workspace, most: usize) -> Result<Vec<String>> {
        self.check(workspace).await?;
        files(&workspace.folder, most).await
    }

    async fn repository_files(
        &self,
        repository: &Path,
        base: Option<&str>,
        most: usize,
    ) -> Result<Vec<String>> {
        files_at_start(repository, base, most).await
    }

    async fn lines(&self, repository: &Path) -> Result<Vec<RepositoryLine>> {
        branches(repository).await
    }

    async fn lines_at(&self, url: &str, anywhere: &Path) -> Result<Vec<RepositoryLine>> {
        branches_at(url, anywhere).await
    }

    async fn home(&self, folder: &Path) -> Result<Option<Home>> {
        home(folder).await
    }

    async fn change_files(&self, workspace: &Workspace) -> Result<Vec<PathBuf>> {
        self.check(workspace).await?;
        change_files(workspace).await
    }

    async fn agent_access(&self, workspace: &Workspace) -> Result<AgentAccess> {
        self.check(workspace).await?;
        agent_access(workspace).await
    }

    fn sets_rules(&self, path: &str) -> bool {
        let name = path.rsplit('/').next().unwrap_or(path);
        [".gitignore", ".gitattributes", ".gitmodules"].contains(&name)
    }
}

impl Git {
    /// Without this, Git would look for a repository in the folders above and answer about that one.
    async fn check(&self, workspace: &Workspace) -> Result<()> {
        if self.detect(&workspace.folder).await? {
            return Ok(());
        }
        Err(Error::not_found("workspace_missing", "The workspace's folder is gone or no longer uses Git."))
    }
}

pub(crate) async fn delete(folder: &Path) -> Result<()> {
    match fs::remove_dir_all(folder).await {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

pub(crate) fn unreachable(problem: &str) -> Error {
    Error::conflict("repository_unreachable", format!("The repository could not be downloaded. {problem}"))
}
