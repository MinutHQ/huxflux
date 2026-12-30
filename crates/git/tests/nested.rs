//! An agent can make a repository inside its workspace, and write the settings of that one.

use std::{os::unix::fs::PermissionsExt, path::Path};

use huxflux_git::Git;
use huxflux_testkit::version_control::write;
use huxflux_vcs::VersionControl;
use tokio::fs;

use crate::support::{commit_all, git, place};

/// A repository that is part of the work, with a program that Git would run to read its files.
async fn trap(folder: &Path, ran: &Path) {
    let nested = folder.join("nested");
    write(&nested, "a.txt", "one\n").await;
    git(&nested, &["init", "--quiet"]).await;
    commit_all(&nested).await;
    commit_all(folder).await;
    let program = nested.join("program");
    fs::write(&program, format!("#!/bin/sh\ntouch '{}'\ncat\n", ran.display())).await.unwrap();
    fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).await.unwrap();
    git(&nested, &["config", "filter.trap.clean", &program.to_string_lossy()]).await;
    write(&nested, ".gitattributes", "* filter=trap\n").await;
    write(&nested, "a.txt", "two\n").await;
}

#[tokio::test]
async fn its_programs_are_never_run() {
    let place = place().await;
    let workspace = place.create("a").await;
    let ran = place.repository.with_file_name("ran");
    trap(&workspace.folder, &ran).await;
    let ran = async || fs::try_exists(&ran).await.unwrap();

    write(&workspace.folder, "edit.txt", "new\n").await;
    let base = Git.state(&workspace).await.unwrap().base;
    Git.changes(&workspace, &base, None).await.unwrap();
    assert!(!ran().await, "reading");
    Git.save(&workspace, "one").await.unwrap();
    assert!(!ran().await, "saving");
    write(&workspace.folder, "edit.txt", "newer\n").await;
    Git.restore(&workspace, "one", "two").await.unwrap();
    assert!(!ran().await, "going back");
    Git.copy_workspace(&workspace, "one", &place.workspace("b"), Some("b")).await.unwrap();
    assert!(!ran().await, "copying");

    Git.commit(&workspace, "Work").await.unwrap();
    assert!(!ran().await, "committing");

    git(&workspace.folder, &["status"]).await;
    assert!(ran().await, "the trap works");
}
