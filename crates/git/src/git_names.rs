//! Names for the branches of workspaces.

use std::path::Path;

use huxflux_kernel::{Error, Result};
use huxflux_vcs::Workspace;

use crate::{
    git_command::{LOCAL, git},
    git_line::checked_out,
    git_published::published,
    git_workspace::{check_name, own_line, repository, save_own_line, since_s},
};

const MOST_TRIES: u32 = 1000;

pub(crate) async fn free_line(repository: &Path, wanted: &str) -> Result<String> {
    check_name(repository, wanted).await?;
    let all = ["for-each-ref", "--format=%(refname)", "refs/heads", "refs/remotes"];
    let known = git(repository, &all, LOCAL).await?.text();
    let known: Vec<&str> = known.lines().filter_map(line_of).collect();
    (1..=MOST_TRIES)
        .map(|number| if number == 1 { wanted.to_owned() } else { format!("{wanted}-{number}") })
        .find(|name| !known.iter().any(|known| collide(known, name)))
        .ok_or_else(|| Error::conflict("line_exists", format!("There already is a branch {wanted}.")))
}

pub(crate) async fn rename_line(workspace: &Workspace, wanted: &str) -> Result<Option<String>> {
    let Some(line) = own_line(workspace).await? else { return Ok(None) };
    if checked_out(&workspace.folder).await?.as_ref() != Some(&line) || is_published(workspace, &line).await?
    {
        return Ok(None);
    }
    if line == wanted {
        return Ok(Some(line));
    }
    let name = free_line(&repository(workspace).await?, wanted).await?;
    git(&workspace.folder, &["branch", "--move", "--", &line, &name], LOCAL).await?;
    save_own_line(workspace, &name).await?;
    Ok(Some(name))
}

/// Also under another name, because someone may already look at that.
async fn is_published(workspace: &Workspace, line: &str) -> Result<bool> {
    let upstream = format!("refs/heads/{line}");
    let known = ["for-each-ref", "--format=%(upstream)", &upstream];
    let copies = git(&workspace.folder, &["for-each-ref", "--format=%(refname)", "refs/remotes"], LOCAL);
    Ok(!git(&workspace.folder, &known, LOCAL).await?.text().trim().is_empty()
        || copies.await?.text().lines().filter_map(line_of).any(|copy| copy == line)
        || !published(&workspace.folder, since_s(workspace).await?).await?.is_empty())
}

fn line_of(branch: &str) -> Option<&str> {
    branch
        .strip_prefix("refs/heads/")
        .or_else(|| Some(branch.strip_prefix("refs/remotes/")?.split_once('/')?.1))
}

/// Git may keep branches as files, so `a` and `a/b` can't both exist, nor `A` and `a` on some systems.
fn collide(one: &str, other: &str) -> bool {
    let (one, other) = (one.to_lowercase(), other.to_lowercase());
    let is_in = |long: &str, short: &str| long.strip_prefix(short).is_some_and(|rest| rest.starts_with('/'));
    one == other || is_in(&one, &other)
}

/// Whether nothing but this branch leads to a commit. Work from another machine can be nowhere else here.
pub(crate) async fn is_only_on(repository: &Path, line: &str, commit: &str) -> Result<bool> {
    let except = format!("--exclude={line}");
    let only = ["rev-list", "--max-count=1", commit, "--not", &except, "--branches", "--tags", "--remotes"];
    Ok(!git(repository, &only, LOCAL).await?.output.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_taken_by_another_or_by_one_inside_it() {
        for taken in ["fix", "Fix", "fix/login"] {
            assert!(collide(taken, "fix"), "{taken}");
        }
        for free in ["fix-login", "a/fix", "a"] {
            assert!(!collide(free, "fix"), "{free}");
        }
    }

    #[test]
    fn copies_count_under_their_own_name() {
        assert_eq!(line_of("refs/remotes/origin/me/fix"), Some("me/fix"));
        assert_eq!(line_of("refs/heads/me/fix"), Some("me/fix"));
        assert_eq!(line_of("refs/tags/v1"), None);
    }
}
