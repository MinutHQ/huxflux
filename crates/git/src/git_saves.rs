//! Copies of the files at one moment. They are in the workspace's notes, so nobody sees them in the repository.

use std::{
    ffi::OsString,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use huxflux_kernel::{Error, Result};
use huxflux_vcs::Workspace;
use tempfile::{Builder, TempDir};
use tokio::fs;

use crate::{
    git_command::{Answer, COPY_FILES, LOCAL, ask_with, commit, failed, git},
    git_line::current_line,
    git_stage::stage,
};

/// Larger new files are left out. They are rarely the user's work, and each copy would take their full size.
const MAX_NEW_FILE: u64 = 100 * 1024 * 1024;

const UNFINISHED: &str = "Unfinished work\n\nHuxflux saved this because the place where it was is gone.";

pub(crate) async fn save(workspace: &Workspace, name: &str) -> Result<()> {
    if read(workspace, name).await?.is_some() {
        return Ok(());
    }
    let copier = Copier::open(workspace, name, None).await?;
    let saved = Saved { tree: copier.tree().await?, commit: commit_now(workspace).await? };
    write(workspace, name, &saved).await
}

pub(crate) async fn restore(workspace: &Workspace, saved: &str, keep_as: &str) -> Result<()> {
    if let Some(operation) = current_line(&workspace.folder).await?.operation {
        let text = format!("Finish the {operation} in this workspace first.");
        return Err(Error::conflict("operation_running", text));
    }
    let then = read(workspace, saved).await?.ok_or_else(not_kept)?.tree;
    let copier = Copier::open(workspace, keep_as, None).await?;
    let now = copier.tree().await?;
    // After an interruption, the files are half changed. The first copy is the one that counts.
    if read(workspace, keep_as).await?.is_none() {
        let commit = commit_now(workspace).await?;
        write(workspace, keep_as, &Saved { tree: now.clone(), commit }).await?;
    }
    change(&workspace.folder, &copier, &now, &then).await
}

/// Gives a new workspace the files of a tree, which `from` can have kept.
pub(crate) async fn fill(workspace: &Workspace, from: Option<&Workspace>, tree: &str) -> Result<()> {
    let copier = Copier::open(workspace, "copy", from).await?;
    let now = copier.tree().await?;
    change(&workspace.folder, &copier, &now, tree).await
}

/// One commit with the files as they are now, and what had to be left out. The same files give the same commit, which is
/// in no branch.
pub(crate) async fn commit_as_it_is(workspace: &Workspace) -> Result<(String, Vec<String>)> {
    let mut copier = Copier::open(workspace, "rescue", None).await?;
    let (tree, left_out) = copier.tree_without().await?;
    let head = commit_now(workspace).await?;
    if copier.git(&["rev-parse", &format!("{head}^{{tree}}")], Vec::new()).await?.text() == tree {
        return Ok((head, left_out));
    }
    let time = copier.git(&["show", "--no-patch", "--format=%ct +0000", &head], Vec::new()).await?.text();
    for (name, value) in [
        ("GIT_AUTHOR_NAME", "Huxflux"),
        ("GIT_AUTHOR_EMAIL", "huxflux@localhost"),
        ("GIT_AUTHOR_DATE", &time),
        ("GIT_COMMITTER_NAME", "Huxflux"),
        ("GIT_COMMITTER_EMAIL", "huxflux@localhost"),
        ("GIT_COMMITTER_DATE", &time),
    ] {
        copier.variables.push((name, value.into()));
    }
    let made = copier.git(&["commit-tree", &tree, "-p", &head, "-m", UNFINISHED], Vec::new()).await?;
    Ok((made.text(), left_out))
}

/// Lets other commands read what is only in the copies.
pub(crate) fn with_copies(workspace: &Workspace) -> (&'static str, OsString) {
    let objects = saves(workspace).join("objects");
    ("GIT_ALTERNATE_OBJECT_DIRECTORIES", quoted(&objects.to_string_lossy()).into())
}

async fn change(folder: &Path, copier: &Copier<'_>, now: &str, then: &str) -> Result<()> {
    let added = ["diff-tree", "-r", "-z", "--no-renames", "--diff-filter=A", "--name-only", now, then];
    let added = copier.git(&added, Vec::new()).await?;
    for path in added.output.split(|byte| *byte == 0).filter(|path| !path.is_empty()) {
        let path = String::from_utf8_lossy(path);
        // What is there now isn't in the copy, because it is ignored or too large.
        if is_there(&folder.join(&*path)).await {
            let text = format!("{path} is in the way, and Huxflux has no copy of it. Move it first.");
            return Err(Error::conflict("file_in_the_way", text));
        }
    }
    let answer = copier.ask(&["read-tree", "-m", "-u", now, then], Vec::new()).await?;
    if answer.succeeded {
        return Ok(());
    }
    let text = format!("The files could not be changed back. Git said: {}", answer.problem);
    Err(Error::conflict("files_not_restored", text))
}

/// Everything that a copy needs. The workspace's own index stays as it is.
struct Copier<'a> {
    folder: &'a Path,
    variables: Vec<(&'static str, OsString)>,
    /// New each time, because a program of an interrupted try can still be writing to its own.
    _place: TempDir,
}

impl<'a> Copier<'a> {
    /// It can read what `other` has kept too.
    async fn open(workspace: &'a Workspace, name: &str, other: Option<&Workspace>) -> Result<Self> {
        let folder = workspace.folder.as_path();
        let objects = saves(workspace).join("objects");
        fs::create_dir_all(&objects).await?;
        remove_left(&saves(workspace), name).await?;
        let place = Builder::new().prefix(&prefix(name)).tempdir_in(saves(workspace))?;
        let index = place.path().join("index");
        let paths = ["rev-parse", "--path-format=absolute", "--git-path", "index", "--git-path", "objects"];
        let paths = git(folder, &paths, LOCAL).await?.text();
        let (own_index, own_objects) = paths.split_once('\n').unwrap_or((&paths, ""));
        copy_with_time(Path::new(own_index), &index).await?;
        let mut known = quoted(own_objects);
        if let Some(other) = other {
            known = format!("{known}:{}", quoted(&saves(other).join("objects").to_string_lossy()));
        }
        let variables = vec![
            ("GIT_INDEX_FILE", index.into_os_string()),
            ("GIT_OBJECT_DIRECTORY", objects.into_os_string()),
            ("GIT_ALTERNATE_OBJECT_DIRECTORIES", known.into()),
        ];
        Ok(Self { folder, variables, _place: place })
    }

    async fn ask(&self, arguments: &[&str], input: Vec<u8>) -> Result<Answer> {
        ask_with(self.folder, arguments, input, &self.variables, COPY_FILES).await
    }

    async fn git(&self, arguments: &[&str], input: Vec<u8>) -> Result<Answer> {
        let answer = self.ask(arguments, input).await?;
        if answer.succeeded { Ok(answer) } else { Err(failed(&answer)) }
    }

    /// The files as they are now.
    async fn tree(&self) -> Result<String> {
        Ok(self.tree_without().await?.0)
    }

    /// With the names of those that had to be left out.
    async fn tree_without(&self) -> Result<(String, Vec<String>)> {
        let left_out = stage(self.folder, &self.variables, Some(MAX_NEW_FILE), COPY_FILES).await?;
        Ok((self.git(&["write-tree"], Vec::new()).await?.text(), left_out))
    }
}

fn prefix(name: &str) -> String {
    format!("{name}.index-")
}

/// From tries that were interrupted by a crash.
async fn remove_left(saves: &Path, name: &str) -> Result<()> {
    let mut entries = fs::read_dir(saves).await?;
    while let Some(entry) = entries.next_entry().await? {
        if entry.file_name().to_string_lossy().starts_with(&prefix(name)) {
            // A program that is still ending can add to it. Then the next try removes it.
            fs::remove_dir_all(entry.path()).await.ok();
        }
    }
    Ok(())
}

fn saves(workspace: &Workspace) -> PathBuf {
    workspace.notes.join("saves")
}

/// Git splits the list of folders at colons.
fn quoted(folder: &str) -> String {
    format!("\"{}\"", folder.replace('\\', "\\\\").replace('"', "\\\""))
}

pub(crate) struct Saved {
    /// Git's name for the files.
    pub(crate) tree: String,
    pub(crate) commit: String,
}

pub(crate) fn not_kept() -> Error {
    Error::not_found("saved_files_missing", "The files from that moment were not kept.")
}

async fn commit_now(workspace: &Workspace) -> Result<String> {
    // Without a commit there would be no workspace.
    commit(&workspace.folder, "HEAD").await?.ok_or_else(not_kept)
}

pub(crate) async fn read(workspace: &Workspace, name: &str) -> Result<Option<Saved>> {
    match fs::read_to_string(saves(workspace).join(name)).await {
        Ok(text) => {
            let (tree, commit) = text.split_once('\n').ok_or_else(not_kept)?;
            Ok(Some(Saved { tree: tree.into(), commit: commit.into() }))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

async fn write(workspace: &Workspace, name: &str, Saved { tree, commit }: &Saved) -> Result<()> {
    let unfinished = saves(workspace).join(format!("{name}.new"));
    fs::write(&unfinished, format!("{tree}\n{commit}")).await?;
    fs::rename(unfinished, saves(workspace).join(name)).await?;
    Ok(())
}

/// Git looks again at files that are as new as the index, so a copy must not look newer.
async fn copy_with_time(from: &Path, to: &Path) -> Result<()> {
    match fs::copy(from, to).await {
        // Nothing was ever added.
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        copied => copied?,
    };
    let time = fs::metadata(from).await?.modified()?;
    let copy = fs::File::options().write(true).open(to).await?.into_std().await;
    copy.set_modified(time)?;
    Ok(())
}

async fn is_there(path: &Path) -> bool {
    !fs::symlink_metadata(path).await.is_err_and(|error| error.kind() == ErrorKind::NotFound)
}
