//! Work that would be lost with this copy of the repository, and a file to keep it in.

use std::path::{Path, PathBuf};

use huxflux_kernel::{Error, Result};
use huxflux_vcs::{Moment, NewWorkspace, Revision, Unsaved, Workspace};
use tokio::fs;

use crate::{
    git_command::{COPY_FILES, LOCAL, ask, ask_with, commit, failed, git},
    git_names::free_line,
    git_published::other_folders,
    git_saves::{commit_as_it_is, with_copies},
    git_workspace::{create_with, remove},
};

/// Long enough to be unique in any repository.
const SHORT: usize = 16;

/// The files as they are now, all branches and everything that was put aside, as far as no remote has them.
pub(crate) async fn unsaved(workspace: &Workspace) -> Result<Unsaved> {
    let folder = &workspace.folder;
    let (now, mut left_out) = commit_as_it_is(workspace).await?;
    let revision = commit(folder, "HEAD").await?.unwrap_or_else(|| now.clone());
    let moment = Moment { revision, files: now.clone() };
    let mut tips = vec![now];
    // Agents make folders of their own next to it.
    for other in other_folders(folder).await? {
        if fs::try_exists(other.join(".git")).await? {
            let other = Workspace { folder: other, notes: workspace.notes.clone() };
            let (commit, more) = commit_as_it_is(&other).await?;
            tips.push(commit);
            left_out.extend(more.iter().map(|path| other.folder.join(path).display().to_string()));
        }
    }
    let branches = git(folder, &["for-each-ref", "--format=%(objectname)", "refs/heads"], LOCAL).await?;
    tips.extend(branches.text().lines().map(Into::into));
    if ask(folder, &["show-ref", "--verify", "--quiet", "refs/stash"], LOCAL).await?.succeeded {
        let aside = git(folder, &["rev-list", "--walk-reflogs", "refs/stash", "--"], LOCAL).await?;
        tips.extend(aside.text().lines().map(Into::into));
    }
    let mut pieces: Vec<String> = Vec::new();
    for tip in tips {
        let mut arguments = vec!["rev-list", "--max-count=1", &tip, "--not", "--remotes"];
        arguments.extend(pieces.iter().map(String::as_str));
        if !read(workspace, &arguments).await?.is_empty() {
            pieces.push(tip);
        }
    }
    Ok(Unsaved { pieces: pieces.into_iter().map(Revision).collect(), left_out, now: Some(moment) })
}

async fn read(workspace: &Workspace, arguments: &[&str]) -> Result<String> {
    let copies = [with_copies(workspace)];
    let answer = ask_with(&workspace.folder, arguments, Vec::new(), &copies, LOCAL).await?;
    if answer.succeeded { Ok(answer.text()) } else { Err(failed(&answer)) }
}

/// Its name says what is in it.
fn line(piece: &Revision) -> String {
    format!("huxflux/saved/{}", piece.0.get(..SHORT).unwrap_or(&piece.0))
}

/// A bundle, which Git can fetch from like from any other repository. It builds on what the remotes have.
pub(crate) async fn pack(workspace: &Workspace, unsaved: &Unsaved, file: &Path) -> Result<&'static str> {
    // A bundle needs names. The repository itself must not get names for what is only in the copies.
    let place = tempfile::tempdir()?;
    let at = place.path();
    git(at, &["init", "--quiet", "--bare"], LOCAL).await?;
    let paths = ["rev-parse", "--path-format=absolute", "--git-path", "objects"];
    let own = git(&workspace.folder, &paths, LOCAL).await?.text();
    let (variable, copies) = with_copies(workspace);
    let objects =
        format!("\"{}\":{}", own.replace('\\', "\\\\").replace('"', "\\\""), copies.to_string_lossy());
    let known = [(variable, objects.into())];
    let run = async |arguments: &[&str], input: String| {
        let answer = ask_with(at, arguments, input.into_bytes(), &known, COPY_FILES).await?;
        if answer.succeeded { Ok(answer) } else { Err(failed(&answer)) }
    };
    for piece in &unsaved.pieces {
        run(&["update-ref", &format!("refs/heads/{}", line(piece)), &piece.0], String::new()).await?;
    }
    let remotes = git(&workspace.folder, &["for-each-ref", "--format=^%(objectname)", "refs/remotes"], LOCAL);
    let wanted = format!("--branches\n{}\n", remotes.await?.text());
    run(&["bundle", "create", "--quiet", &file.to_string_lossy(), "--stdin"], wanted).await?;
    Ok("bundle")
}

/// All that is in the files comes along, but only the work of then gets a branch. The rest has names that `git branch`
/// and a push leave out.
pub(crate) async fn bring_back(
    workspace: &Workspace,
    new: &NewWorkspace,
    was: &Moment,
    files: &[PathBuf],
) -> Result<()> {
    let repository = &new.repository;
    let is_older = fs::try_exists(workspace.folder.join(".git")).await?;
    if is_older && commit_as_it_is(workspace).await.is_ok_and(|(now, _)| now == was.files) {
        return Ok(());
    }
    if is_older {
        remove(workspace, true).await?;
    }
    let mut problem = String::new();
    for file in files {
        let file = file.to_string_lossy();
        let names = "+refs/heads/huxflux/saved/*:refs/huxflux/saved/*";
        let fetch = ["fetch", "--quiet", "--no-tags", "--no-write-fetch-head", &file, names];
        let answer = ask(repository, &fetch, COPY_FILES).await?;
        // The others are extra, so only what is missing in the end matters.
        if !answer.succeeded && problem.is_empty() {
            problem = answer.problem;
        }
    }
    for wanted in [&was.revision, &was.files] {
        if commit(repository, wanted).await?.is_none() {
            let text = format!("The saved work doesn't fit this copy of the repository. Git said: {problem}");
            return Err(Error::not_found("saved_work_missing", text));
        }
    }
    let line = match &new.line {
        Some(line) => Some(own_or_free(repository, line, &was.revision, is_older).await?),
        None => None,
    };
    create_with(workspace, &NewWorkspace { line, ..new.clone() }, was).await
}

/// The same name, if everything under it is part of this work. A branch that is here stays, unless it is `left_over` from
/// the same workspace.
async fn own_or_free(repository: &Path, line: &str, revision: &str, left_over: bool) -> Result<String> {
    let (own, theirs) = (format!("refs/heads/{line}"), format!("refs/remotes/origin/{line}"));
    for branch in [&own, &theirs] {
        if let Some(there) = commit(repository, branch).await?
            && !ask(repository, &["merge-base", "--is-ancestor", &there, revision], LOCAL).await?.succeeded
        {
            return free_line(repository, line).await;
        }
    }
    if commit(repository, &own).await?.is_none() {
        return Ok(line.to_owned());
    }
    // Git refuses to delete it if some folder is on it.
    let gone = left_over && ask(repository, &["branch", "--quiet", "-D", "--", line], LOCAL).await?.succeeded;
    if gone { Ok(line.to_owned()) } else { free_line(repository, line).await }
}
