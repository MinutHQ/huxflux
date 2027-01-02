//! Which checks a repository wants before a commit. Nothing here may run them by itself.

use std::{os::unix::fs::PermissionsExt, path::Path};

use huxflux_git::Git;
use huxflux_testkit::version_control::write;
use huxflux_vcs::VersionControl;
use tokio::{fs, process::Command};

use crate::support::{from, git, place};

async fn hook(folder: &Path, mode: u32) {
    fs::create_dir_all(folder).await.unwrap();
    let file = folder.join("pre-commit");
    fs::write(&file, "#!/bin/sh\necho $GIT_EDITOR $GIT_DIR; echo ran >> ran.txt\nexit 3\n").await.unwrap();
    fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).await.unwrap();
}

/// What running them printed, and if they passed.
async fn run(folder: &Path, command: &str) -> (bool, String) {
    let mut shell = Command::new("sh");
    let output = shell.args(["-c", command]).env("GIT_DIR", "/elsewhere").current_dir(folder).output();
    let output = output.await.unwrap();
    (output.status.success(), String::from_utf8(output.stdout).unwrap().trim().to_owned())
}

#[tokio::test]
async fn hooks_are_found_where_git_looks_for_them_and_do_not_run_by_themselves() {
    let place = place().await;
    let workspace = place.workspace("a");
    Git.create_workspace(&workspace, &from(&place.repository, "a", None)).await.unwrap();
    let folder = &workspace.folder;
    write(folder, "new.txt", "1").await;
    assert_eq!(Git.prepare_commit(&workspace).await.unwrap(), None);

    let usual = place.repository.join(".git/hooks");
    hook(&usual, 0o644).await;
    assert_eq!(Git.prepare_commit(&workspace).await.unwrap(), None, "Git doesn't run it either");
    hook(&usual, 0o755).await;
    let command = Git.prepare_commit(&workspace).await.unwrap().unwrap();
    assert!(!folder.join("ran.txt").exists());
    assert_eq!(run(folder, &command).await, (false, ":".into()));
    assert!(folder.join("ran.txt").exists());

    // Another folder counts instead, as tools such as Husky set it. It is a folder of each workspace then.
    git(&place.repository, &["config", "core.hooksPath", "it's/mine"]).await;
    assert_eq!(Git.prepare_commit(&workspace).await.unwrap(), None);
    hook(&folder.join("it's/mine"), 0o755).await;
    let command = Git.prepare_commit(&workspace).await.unwrap().unwrap();
    assert_eq!(run(folder, &command).await, (false, ":".into()));
    fs::remove_file(folder.join("it's/mine/pre-commit")).await.unwrap();
    let (passed, said) = run(folder, &command).await;
    assert!(!passed && said.contains("can't be opened"), "{said}");
}

#[tokio::test]
async fn hooks_in_the_settings_run_one_after_the_other() {
    let place = place().await;
    let workspace = place.workspace("a");
    Git.create_workspace(&workspace, &from(&place.repository, "a", None)).await.unwrap();
    let folder = &workspace.folder;
    write(folder, "new.txt", "1").await;
    for (name, event, command) in [
        ("one", "pre-commit", "echo one # and a remark"),
        ("off", "pre-commit", "echo off"),
        ("other", "post-commit", "echo other"),
        ("two", "pre-commit", "echo two; false"),
        ("three", "pre-commit", "echo three"),
    ] {
        git(&place.repository, &["config", &format!("hook.{name}.event"), event]).await;
        git(&place.repository, &["config", &format!("hook.{name}.command"), command]).await;
    }
    git(&place.repository, &["config", "hook.off.enabled", "false"]).await;
    let command = Git.prepare_commit(&workspace).await.unwrap().unwrap();
    assert_eq!(run(folder, &command).await, (false, "one\ntwo".into()));
}

#[tokio::test]
async fn what_the_checks_added_is_committed_and_nothing_else() {
    let place = place().await;
    let workspace = place.workspace("a");
    Git.create_workspace(&workspace, &from(&place.repository, "a", None)).await.unwrap();
    let folder = &workspace.folder;
    write(folder, "new.txt", "1").await;
    Git.prepare_commit(&workspace).await.unwrap();
    write(folder, "new.txt", "better").await;
    git(folder, &["add", "new.txt"]).await;
    write(folder, "late.txt", "unchecked").await;
    Git.commit_prepared(&workspace, "Work").await.unwrap();
    assert_eq!(git(folder, &["show", "--format=", "--name-only", "HEAD"]).await, "new.txt");
    assert_eq!(git(folder, &["show", "HEAD:new.txt"]).await, "better");
}
