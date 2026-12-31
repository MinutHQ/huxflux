//! Work that would be lost with this copy of the repository, and ways to keep it.

use std::path::Path;

use huxflux_kernel::Result;
use huxflux_vcs::{Rescued, Revision, Unsaved, Workspace};
use tokio::fs;

use crate::{
    git_command::{COPY_FILES, LOCAL, ask, ask_with, failed, git},
    git_published::{Remote, other_folders},
    git_saves::{commit_as_it_is, with_copies},
    git_send::{PUSH, refused, remote_to_push_to},
};

/// Long enough to be unique in any repository.
const SHORT: usize = 16;

/// The files as they are now, all branches and everything that was put aside, as far as no remote has them.
pub(crate) async fn unsaved(workspace: &Workspace) -> Result<Unsaved> {
    let folder = &workspace.folder;
    let (now, mut left_out) = commit_as_it_is(workspace).await?;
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
    let secret = secret(workspace, &pieces).await?;
    Ok(Unsaved { pieces: pieces.into_iter().map(Revision).collect(), secret, left_out })
}

async fn secret(workspace: &Workspace, pieces: &[String]) -> Result<Option<String>> {
    if pieces.is_empty() {
        return Ok(None);
    }
    let mut arguments = vec!["log", "--no-renames", "--diff-filter=A", "--name-only", "--format=", "-z"];
    arguments.extend(pieces.iter().map(String::as_str));
    arguments.extend(["--not", "--remotes"]);
    let added = read(workspace, &arguments).await?;
    Ok(added.split('\0').map(str::trim).find(|path| may_be_secret(path)).map(Into::into))
}

async fn read(workspace: &Workspace, arguments: &[&str]) -> Result<String> {
    let copies = [with_copies(workspace)];
    let answer = ask_with(&workspace.folder, arguments, Vec::new(), &copies, LOCAL).await?;
    if answer.succeeded { Ok(answer.text()) } else { Err(failed(&answer)) }
}

/// Its name says what is in it, so sending it twice changes nothing.
fn line(piece: &Revision) -> String {
    format!("huxflux/saved/{}", piece.0.get(..SHORT).unwrap_or(&piece.0))
}

pub(crate) async fn rescue(workspace: &Workspace, unsaved: &Unsaved, only_try: bool) -> Result<Rescued> {
    let Remote { name, address } = remote_to_push_to(&workspace.folder).await?;
    let lines: Vec<String> = unsaved.pieces.iter().map(line).collect();
    let mut arguments = vec!["push", "--porcelain", "--recurse-submodules=no"];
    arguments.extend(only_try.then_some("--dry-run"));
    arguments.push(&name);
    let pairs = unsaved.pieces.iter().zip(&lines);
    let what: Vec<String> = pairs.map(|(piece, line)| format!("{}:refs/heads/{line}", piece.0)).collect();
    arguments.extend(what.iter().map(String::as_str));
    let copies = [with_copies(workspace)];
    let answer = ask_with(&workspace.folder, &arguments, Vec::new(), &copies, PUSH).await?;
    if answer.succeeded { Ok(Rescued { address, lines }) } else { Err(refused(&answer)) }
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

/// Does the name of this file say that it can hold a password or a key?
fn may_be_secret(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let is_example = [".example", ".sample", ".template", ".dist"].iter().any(|end| name.ends_with(end));
    let is_known = [".npmrc", ".netrc", ".pypirc", ".git-credentials", "credentials", "credentials.json"]
        .contains(&name.as_str());
    let is_key = [".pem", ".key", ".p12", ".pfx", ".jks", ".keystore"].iter().any(|end| name.ends_with(end))
        || ["id_rsa", "id_ed25519", "id_ecdsa"].contains(&name.as_str());
    !is_example && (is_known || is_key || name == ".env" || name.starts_with(".env."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_that_can_hold_a_password_are_known_by_name() {
        for name in [".env", "a/.env.local", "x/server.KEY", "id_rsa", ".aws/credentials", ".npmrc"] {
            assert!(may_be_secret(name), "{name}");
        }
        for name in [".env.example", "environment.ts", "keys.rs", "id_rsa.pub", ".env/readme.md", "monkey"] {
            assert!(!may_be_secret(name), "{name}");
        }
    }
}
