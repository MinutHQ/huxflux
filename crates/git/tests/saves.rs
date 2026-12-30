use std::path::Path;

use huxflux_git::Git;
use huxflux_testkit::version_control::write;
use huxflux_vcs::VersionControl;
use tokio::{fs, process::Command};

use crate::support::{commit_all, git, head, place};

async fn text(folder: &Path, path: &str) -> String {
    fs::read_to_string(folder.join(path)).await.unwrap_or_else(|error| error.kind().to_string())
}

#[tokio::test]
async fn commits_the_branch_and_what_is_staged_stay_as_they_are() {
    let place = place().await;
    let workspace = place.create("a").await;
    let folder = &workspace.folder;
    write(folder, "edit.txt", "before\n").await;
    Git.save(&workspace, "one").await.unwrap();
    write(folder, "edit.txt", "committed\n").await;
    let commit = commit_all(folder).await;
    write(folder, "edit.txt", "staged\n").await;
    git(folder, &["add", "edit.txt"]).await;

    Git.restore(&workspace, "one", "two").await.unwrap();
    assert_eq!(text(folder, "edit.txt").await, "before\n");
    assert_eq!(head(&workspace).await, commit);
    assert_eq!(git(folder, &["branch", "--show-current"]).await, "huxflux/a");
    assert_eq!(git(folder, &["show", ":edit.txt"]).await, "staged");
}

#[tokio::test]
async fn nobody_sees_the_copies_in_the_repository() {
    let place = place().await;
    let workspace = place.create("a").await;
    let seen = async || {
        let refs = git(&workspace.folder, &["for-each-ref"]).await;
        let log = git(&workspace.folder, &["log", "--all", "--oneline"]).await;
        let objects = git(&workspace.folder, &["count-objects"]).await;
        (refs, log, objects)
    };
    let before = seen().await;
    write(&workspace.folder, "new.txt", "x\n").await;
    Git.save(&workspace, "one").await.unwrap();
    assert_eq!(seen().await, before);
}

#[tokio::test]
async fn files_without_a_copy_are_never_touched() {
    let place = place().await;
    let workspace = place.create("a").await;
    let folder = &workspace.folder;
    write(folder, "notes.txt", "mine\n").await;
    write(folder, "video.bin", "").await;
    let video = fs::File::options().write(true).open(folder.join("video.bin")).await.unwrap();
    // Without content, so that it takes no space.
    video.set_len(200 * 1024 * 1024).await.unwrap();
    Git.save(&workspace, "one").await.unwrap();

    write(folder, ".gitignore", "notes.txt\nout/\n").await;
    write(folder, "notes.txt", "newer\n").await;
    write(folder, "out/build", "x").await;
    let refused = Git.restore(&workspace, "one", "two").await.unwrap_err();
    assert_eq!(refused.code(), "file_in_the_way");
    assert!(refused.message().starts_with("notes.txt "), "{refused}");
    assert_eq!(text(folder, ".gitignore").await, "notes.txt\nout/\n", "nothing changed");

    fs::rename(folder.join("notes.txt"), folder.join("out/notes.txt")).await.unwrap();
    Git.restore(&workspace, "one", "three").await.unwrap();
    assert_eq!(text(folder, "notes.txt").await, "mine\n");
    assert_eq!(text(folder, "out/build").await, "x");
    assert_eq!(text(folder, "out/notes.txt").await, "newer\n");
    assert!(folder.join("video.bin").exists());
}

#[tokio::test]
async fn an_interrupted_return_can_be_repeated_without_losing_the_first_copy() {
    let place = place().await;
    let workspace = place.create("a").await;
    let folder = &workspace.folder;
    write(folder, "edit.txt", "then\n").await;
    write(folder, "keep.txt", "then\n").await;
    Git.save(&workspace, "one").await.unwrap();
    write(folder, "edit.txt", "now\n").await;
    write(folder, "keep.txt", "now\n").await;
    Git.save(&workspace, "two").await.unwrap();
    // As if it had stopped after the first file.
    write(folder, "edit.txt", "then\n").await;

    Git.restore(&workspace, "one", "two").await.unwrap();
    assert_eq!(
        (text(folder, "edit.txt").await, text(folder, "keep.txt").await),
        ("then\n".into(), "then\n".into())
    );
    Git.restore(&workspace, "two", "three").await.unwrap();
    assert_eq!(
        (text(folder, "edit.txt").await, text(folder, "keep.txt").await),
        ("now\n".into(), "now\n".into())
    );
}

#[tokio::test]
async fn the_users_own_folder_keeps_its_files_when_its_copies_go() {
    let place = place().await;
    let mut workspace = place.workspace("a");
    workspace.folder.clone_from(&place.repository);
    Git.use_folder(&workspace).await.unwrap();
    write(&workspace.folder, "new.txt", "x\n").await;
    Git.save(&workspace, "one").await.unwrap();
    fs::remove_file(workspace.folder.join("new.txt")).await.unwrap();
    Git.restore(&workspace, "one", "two").await.unwrap();
    Git.remove_workspace(&workspace, true).await.unwrap();
    assert_eq!(text(&workspace.folder, "new.txt").await, "x\n");
    assert!(!workspace.notes.exists());
}

#[tokio::test]
async fn half_a_rebase_is_finished_first() {
    let place = place().await;
    let workspace = place.create("a").await;
    write(&workspace.folder, "edit.txt", "mine\n").await;
    commit_all(&workspace.folder).await;
    Git.save(&workspace, "one").await.unwrap();
    write(&place.repository, "edit.txt", "theirs\n").await;
    commit_all(&place.repository).await;
    let rebase = ["-c", "user.name=Test", "-c", "user.email=test@example.com", "rebase", "main"];
    let rebase = Command::new("git").current_dir(&workspace.folder).args(rebase).output().await.unwrap();
    assert!(!rebase.status.success(), "it stops at the conflict");
    let refused = Git.restore(&workspace, "one", "two").await;
    assert_eq!(refused.unwrap_err().code(), "operation_running");
}
