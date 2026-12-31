use std::{
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use huxflux_kernel::{Error, Result};
use huxflux_vcs::{Moment, NewWorkspace, Revision, State, Workspace};
use serde::{Deserialize, Serialize};
use tokio::{fs, time::sleep};

use crate::{
    git_command::{
        ATTEMPTS, BETWEEN_ATTEMPTS, COPY_FILES, IGNORE_NESTED, LOCAL, ask, commit, failed, git, met_another,
        worktree,
    },
    git_names::{free_line, is_only_on},
    git_saves::{fill, not_kept, read},
    git_system::delete,
};

/// Saved before the workspace is made, so an interrupted attempt can be cleaned up.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Notes {
    /// False if the folder is the user's. Then it is never deleted.
    own: bool,
    repository: PathBuf,
    /// Made for this workspace.
    line: Option<String>,
    start: Start,
    /// The commit that the folder was made from. Missing if that is the start.
    #[serde(default)]
    made_from: Option<String>,
    ready: bool,
    /// Work from before this belongs to someone else.
    #[serde(default)]
    since_s: u64,
}

impl Notes {
    fn first_commit(&self) -> &str {
        self.made_from.as_deref().unwrap_or(&self.start.commit)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Start {
    /// The branch it started from. When the work is updated with it, the base moves along.
    branch: Option<String>,
    pub(crate) commit: String,
}

pub(crate) async fn create(workspace: &Workspace, new: &NewWorkspace) -> Result<()> {
    if is_ready(workspace).await? {
        return Ok(());
    }
    let repository = &new.repository;
    if let Some(line) = &new.line {
        check_line(repository, line).await?;
    }
    let start = start_of(new, new.from.is_some()).await?;
    let made_from = match &new.from {
        Some(line) => existing(repository, line).await?.map(|from| from.commit),
        None => None,
    };
    let notes = Notes {
        own: true,
        repository: repository.clone(),
        line: new.line.clone(),
        start,
        made_from,
        ready: false,
        since_s: now_s(),
    };
    add(workspace, &notes).await?;
    save_notes(workspace, &Notes { ready: true, ..notes }).await
}

/// Earlier work can go on, also if what it was meant for is gone.
async fn start_of(new: &NewWorkspace, is_earlier: bool) -> Result<Start> {
    match find_start(&new.repository, new.base.as_deref()).await {
        Err(_) if is_earlier => find_start(&new.repository, None).await,
        start => start,
    }
}

/// What a workspace with this base begins with.
pub(crate) async fn files_at_start(
    repository: &Path,
    base: Option<&str>,
    most: usize,
) -> Result<Vec<String>> {
    let start = find_start(repository, base).await?;
    let answer = git(repository, &["ls-tree", "-r", "-z", "--name-only", &start.commit], LOCAL).await?;
    let paths = answer.output.split(|byte| *byte == 0).filter(|path| !path.is_empty()).take(most);
    Ok(paths.map(|path| String::from_utf8_lossy(path).into_owned()).collect())
}

/// With work that began elsewhere. The repository has the revisions already.
pub(crate) async fn create_with(workspace: &Workspace, new: &NewWorkspace, was: &Moment) -> Result<()> {
    if is_ready(workspace).await? {
        return Ok(());
    }
    let notes = Notes {
        own: true,
        repository: new.repository.clone(),
        line: new.line.clone(),
        start: start_of(new, true).await?,
        made_from: Some(was.revision.clone()),
        ready: false,
        since_s: now_s(),
    };
    add(workspace, &notes).await?;
    finish(workspace, notes, None, &format!("{}^{{tree}}", was.files)).await
}

/// Leaves nothing if it fails.
async fn finish(to: &Workspace, notes: Notes, from: Option<&Workspace>, tree: &str) -> Result<()> {
    if let Err(error) = fill(to, from, tree).await {
        undo(to, &notes).await?;
        delete(&to.notes).await?;
        return Err(error);
    }
    save_notes(to, &Notes { ready: true, ..notes }).await
}

pub(crate) async fn copy(from: &Workspace, saved: &str, to: &Workspace, line: Option<&str>) -> Result<()> {
    if is_ready(to).await? {
        return Ok(());
    }
    let source = read_notes(from).await?.ok_or_else(not_ours)?;
    let saved = read(from, saved).await?.ok_or_else(not_kept)?;
    let line = match line {
        Some(line) => Some(free_line(&source.repository, line).await?),
        None => None,
    };
    let notes =
        Notes { own: true, line, made_from: Some(saved.commit), ready: false, since_s: now_s(), ..source };
    add(to, &notes).await?;
    finish(to, notes, Some(from), &saved.tree).await
}

/// If not, there is nothing left of an earlier attempt.
async fn is_ready(workspace: &Workspace) -> Result<bool> {
    if let Some(notes) = read_notes(workspace).await? {
        if notes.ready {
            return Ok(true);
        }
        undo(workspace, &notes).await?;
    } else if fs::try_exists(&workspace.folder).await? {
        return Err(Error::conflict("folder_exists", "There already is a folder at this place."));
    }
    Ok(false)
}

/// Makes the folder and the branch, or leaves nothing.
async fn add(workspace: &Workspace, notes: &Notes) -> Result<()> {
    save_notes(workspace, notes).await?;
    let folder = workspace.folder.to_string_lossy();
    let mut add = vec!["worktree", "add", "--quiet", "--no-track"];
    match &notes.line {
        Some(line) => add.extend(["-b", line]),
        None => add.push("--detach"),
    }
    add.extend(["--", &folder, notes.first_commit()]);
    let mut left = ATTEMPTS;
    loop {
        let answer = ask(&notes.repository, &add, COPY_FILES).await?;
        if answer.succeeded {
            return Ok(());
        }
        undo(workspace, notes).await?;
        left -= 1;
        if !met_another(&answer) || left == 0 {
            delete(&workspace.notes).await?;
            return Err(failed(&answer));
        }
        sleep(BETWEEN_ATTEMPTS).await;
    }
}

pub(crate) async fn use_folder(workspace: &Workspace, base: Option<&str>) -> Result<()> {
    if read_notes(workspace).await?.is_some() {
        return Ok(());
    }
    let base = match base {
        Some(line) => existing(&workspace.folder, line).await?,
        None => None,
    };
    let start = if let Some(start) = base {
        start
    } else {
        let commit = commit(&workspace.folder, "HEAD").await?.ok_or_else(|| no_start("HEAD"))?;
        Start { branch: None, commit }
    };
    let notes = Notes {
        own: false,
        repository: workspace.folder.clone(),
        line: None,
        start,
        made_from: None,
        ready: true,
        since_s: now_s(),
    };
    save_notes(workspace, &notes).await
}

pub(crate) async fn remove(workspace: &Workspace, discard_changes: bool) -> Result<()> {
    let Some(notes) = read_notes(workspace).await? else {
        return Ok(());
    };
    if !notes.own {
        return delete(&workspace.notes).await;
    }
    let is_there = fs::try_exists(workspace.folder.join(".git")).await?;
    if is_there && notes.ready && !discard_changes && has_unsaved(&workspace.folder).await? {
        let text = "The workspace has changes or commits that would be lost.";
        return Err(Error::conflict("unsaved_changes", text));
    }
    if fs::try_exists(&notes.repository).await? {
        undo(workspace, &notes).await?;
    } else {
        delete(&workspace.folder).await?;
    }
    delete(&workspace.notes).await
}

pub(crate) async fn state(workspace: &Workspace) -> Result<State> {
    let notes = read_notes(workspace).await?.ok_or_else(not_ours)?;
    let folder = &workspace.folder;
    let status = status(folder).await?;
    let revision = status.commit.unwrap_or_else(|| notes.start.commit.clone());
    let from = notes.start.branch.as_deref().unwrap_or(&notes.start.commit);
    // Fails if that branch is gone or shares no history. Then the first commit is the best answer.
    let shared = ask(folder, &["merge-base", &revision, from], LOCAL).await?;
    let base = if shared.succeeded { shared.text() } else { notes.start.commit };
    Ok(State { revision: Revision(revision), base: Revision(base), clean: status.clean })
}

/// Git saves times in whole seconds too.
fn now_s() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

pub(crate) async fn since_s(workspace: &Workspace) -> Result<u64> {
    Ok(read_notes(workspace).await?.map_or(0, |notes| notes.since_s))
}

/// The branch that was made for this workspace, unless it is the user's own folder.
pub(crate) async fn own_line(workspace: &Workspace) -> Result<Option<String>> {
    Ok(read_notes(workspace).await?.and_then(|notes| notes.line))
}

pub(crate) async fn save_own_line(workspace: &Workspace, line: &str) -> Result<()> {
    let Some(notes) = read_notes(workspace).await? else { return Ok(()) };
    save_notes(workspace, &Notes { line: Some(line.to_owned()), ..notes }).await
}

/// The branch it is compared with, such as `refs/heads/main`.
pub(crate) async fn started_from(workspace: &Workspace) -> Result<Option<String>> {
    Ok(read_notes(workspace).await?.and_then(|notes| notes.start.branch))
}

/// Where its lines are.
pub(crate) async fn repository(workspace: &Workspace) -> Result<PathBuf> {
    Ok(read_notes(workspace).await?.map_or_else(|| workspace.folder.clone(), |notes| notes.repository))
}

struct Status {
    commit: Option<String>,
    clean: bool,
}

async fn status(folder: &Path) -> Result<Status> {
    let arguments = ["status", "--porcelain=v2", "--branch", "--untracked-files=normal", IGNORE_NESTED, "-z"];
    let answer = git(folder, &arguments, LOCAL).await?;
    let mut status = Status { commit: None, clean: true };
    for part in String::from_utf8_lossy(&answer.output).split_terminator('\0') {
        if let Some(oid) = part.strip_prefix("# branch.oid ") {
            status.commit = (oid != "(initial)").then(|| oid.to_owned());
        } else if !part.starts_with("# ") {
            status.clean = false;
        }
    }
    Ok(status)
}

/// Files that aren't committed, or commits that no branch or tag leads to.
async fn has_unsaved(folder: &Path) -> Result<bool> {
    if !status(folder).await?.clean {
        return Ok(true);
    }
    let only_here = ["rev-list", "--max-count=1", "HEAD", "--not", "--branches", "--tags", "--remotes"];
    Ok(!git(folder, &only_here, LOCAL).await?.output.is_empty())
}

/// Removes the folder, and the branch if nothing was committed to it.
async fn undo(workspace: &Workspace, notes: &Notes) -> Result<()> {
    if !notes.own {
        return Ok(());
    }
    let folder = workspace.folder.to_string_lossy();
    delete(&workspace.folder).await?;
    let known = worktree(&notes.repository, &["list", "--porcelain", "-z"]).await?;
    let entry = format!("worktree {folder}");
    if String::from_utf8_lossy(&known.output).split('\0').any(|line| line == entry) {
        worktree(&notes.repository, &["remove", "--force", "--force", "--", &folder]).await?;
    }
    if let Some(line) = &notes.line {
        let branch = format!("refs/heads/{line}");
        if commit(&notes.repository, &branch).await?.as_deref() == Some(notes.first_commit())
            && !(notes.ready && is_only_on(&notes.repository, line, notes.first_commit()).await?)
        {
            git(&notes.repository, &["update-ref", "-d", &branch, notes.first_commit()], LOCAL).await?;
        }
    }
    Ok(())
}

/// Returns the full name.
pub(crate) async fn check_name(repository: &Path, line: &str) -> Result<String> {
    let branch = format!("refs/heads/{line}");
    if line.starts_with('-') || !ask(repository, &["check-ref-format", &branch], LOCAL).await?.succeeded {
        return Err(Error::invalid("invalid_line", format!("{line} is not a valid branch name.")));
    }
    Ok(branch)
}

async fn check_line(repository: &Path, line: &str) -> Result<()> {
    let branch = check_name(repository, line).await?;
    if commit(repository, &branch).await?.is_some() {
        return Err(Error::conflict("line_exists", format!("There already is a branch {line}.")));
    }
    Ok(())
}

pub(crate) async fn find_start(repository: &Path, base: Option<&str>) -> Result<Start> {
    let name = match base {
        Some(base) => base.to_owned(),
        None => main_branch(repository).await?,
    };
    existing(repository, &name).await?.ok_or_else(|| no_start(&name))
}

async fn existing(repository: &Path, name: &str) -> Result<Option<Start>> {
    let (remote, local) = (format!("refs/remotes/origin/{name}"), format!("refs/heads/{name}"));
    let found = (commit(repository, &remote).await?, commit(repository, &local).await?);
    let (branch, commit) = match found {
        (Some(theirs), Some(ours)) => {
            // Local work that isn't pushed is included, but an old local branch is not used.
            let ahead = ask(repository, &["merge-base", "--is-ancestor", &theirs, &ours], LOCAL).await?;
            if ahead.succeeded { (Some(local), ours) } else { (Some(remote), theirs) }
        }
        (Some(theirs), None) => (Some(remote), theirs),
        (None, Some(ours)) => (Some(local), ours),
        (None, None) => {
            let Some(other) = commit(repository, name).await? else { return Ok(None) };
            (None, other)
        }
    };
    Ok(Some(Start { branch, commit }))
}

async fn main_branch(repository: &Path) -> Result<String> {
    for (head, prefix) in [("refs/remotes/origin/HEAD", "refs/remotes/origin/"), ("HEAD", "refs/heads/")] {
        let answer = ask(repository, &["symbolic-ref", "--quiet", head], LOCAL).await?;
        if let Some(name) = answer.text().strip_prefix(prefix) {
            return Ok(name.to_owned());
        }
    }
    Ok("HEAD".into())
}

fn not_ours() -> Error {
    Error::not_found("workspace_missing", "This workspace was not created here.")
}

fn no_start(name: &str) -> Error {
    Error::not_found("base_missing", format!("The repository has no commits on {name}."))
}

fn notes_file(workspace: &Workspace) -> PathBuf {
    workspace.notes.join("git.json")
}

async fn read_notes(workspace: &Workspace) -> Result<Option<Notes>> {
    let file = notes_file(workspace);
    if !fs::try_exists(&file).await? {
        return Ok(None);
    }
    Ok(Some(serde_json::from_slice(&fs::read(file).await?)?))
}

async fn save_notes(workspace: &Workspace, notes: &Notes) -> Result<()> {
    fs::create_dir_all(&workspace.notes).await?;
    // Replaced in one step, so it is never half written.
    let new = workspace.notes.join("git.json.new");
    fs::write(&new, serde_json::to_vec(notes)?).await?;
    fs::rename(new, notes_file(workspace)).await?;
    Ok(())
}
