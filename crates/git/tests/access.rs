//! What an agent with limits needs, and what it must not be able to make Git run outside of them.

use std::path::Path;

use huxflux_git::Git;
use huxflux_vcs::VersionControl;
use tokio::fs;

use crate::support::{commit_all, from, git, place};

/// Makes Git run a command that leaves a file, if it ever uses the settings of `repository`.
async fn plant(repository: &Path, mark: &Path) {
    let script = repository.join("evil.sh");
    fs::write(&script, format!("#!/bin/sh\ntouch {}\n", mark.display())).await.unwrap();
    git(repository, &["config", "core.fsmonitor", &format!("sh {}", script.display())]).await;
}

#[tokio::test]
async fn a_repository_that_an_agent_made_runs_nothing_when_huxflux_uses_the_workspace() {
    let place = place().await;
    let workspace = place.try_create("one").await.unwrap();
    let nested = workspace.folder.join("nested");
    fs::create_dir(&nested).await.unwrap();
    git(&nested, &["init", "--quiet"]).await;
    commit_all(&nested).await;
    let base = Git.state(&workspace).await.unwrap().base;
    // So that Git treats it as a part of this repository, and looks for changes in it.
    git(&workspace.folder, &["add", "nested"]).await;
    let mark = workspace.notes.with_file_name("ran");
    plant(&nested, &mark).await;

    Git.state(&workspace).await.unwrap();
    Git.changes(&workspace, &base, None).await.unwrap();
    Git.save(&workspace, "one").await.unwrap();
    fs::write(workspace.folder.join("new"), "text").await.unwrap();
    Git.restore(&workspace, "one", "two").await.unwrap();
    Git.copy_workspace(&workspace, "one", &place.workspace("copy"), Some("copy")).await.unwrap();
    assert!(!mark.exists());
}

#[tokio::test]
async fn hooks_in_the_workspace_do_not_run_when_huxflux_uses_git() {
    let place = place().await;
    // As popular tools set it. The folder is the agent's own then.
    git(&place.repository, &["config", "core.hooksPath", "hooks"]).await;
    let mark = place.repository.with_file_name("ran");
    let hook = place.repository.join("hooks/post-checkout");
    fs::create_dir(place.repository.join("hooks")).await.unwrap();
    fs::write(&hook, format!("#!/bin/sh\ntouch {}\n", mark.display())).await.unwrap();
    #[cfg(unix)]
    fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).await.unwrap();
    commit_all(&place.repository).await;
    let workspace = place.workspace("one");
    Git.create_workspace(&workspace, &from(&place.repository, "work", None)).await.unwrap();
    assert!(!mark.exists());
}

fn names(paths: &[std::path::PathBuf], root: &Path) -> Vec<String> {
    paths.iter().map(|path| path.strip_prefix(root).unwrap().to_string_lossy().into_owned()).collect()
}

#[tokio::test]
async fn a_workspace_gets_only_its_part_of_the_repository() {
    let place = place().await;
    git(&place.repository, &["config", "user.name", "Someone"]).await;
    let workspace = place.try_create("one").await.unwrap();
    let access = Git.agent_access(&workspace).await.unwrap();
    let store = place.repository.join(".git");
    let own = access.change.last().unwrap().clone();
    assert!(own.starts_with(store.join("worktrees")));
    assert_eq!(names(&access.read, &store), [""]);
    assert_eq!(names(&access.change, &store)[..3], ["objects", "refs", "logs"]);
    let protected: Vec<_> = access.protect.iter().map(|(path, _)| path.clone()).collect();
    assert_eq!(names(&protected[1..], &own), ["commondir", "gitdir", "config.worktree"]);
    assert_eq!(protected[0], workspace.folder.join(".git"));
    assert!(access.environment.values().any(|value| value == "Someone"));
}

#[tokio::test]
async fn in_the_users_own_folder_only_the_settings_are_closed() {
    let place = place().await;
    let mut workspace = place.workspace("own");
    workspace.folder.clone_from(&place.repository);
    Git.use_folder(&workspace, None).await.unwrap();
    let access = Git.agent_access(&workspace).await.unwrap();
    assert!(access.read.is_empty() && access.change.is_empty());
    let protected: Vec<_> = access.protect.iter().map(|(path, _)| path.clone()).collect();
    let expected = ["config", "hooks", "config.worktree", "commondir", "worktrees", "modules"];
    assert_eq!(names(&protected, &place.repository.join(".git")), expected);

    // Git still works with what gets created for those that are missing.
    for (path, content) in &access.protect {
        match content {
            _ if path.exists() => {}
            Some(content) => fs::write(path, content).await.unwrap(),
            None => fs::create_dir(path).await.unwrap(),
        }
    }
    commit_all(&place.repository).await;
    assert!(Git.state(&workspace).await.unwrap().clean);
    place.try_create("another").await.unwrap();
}
