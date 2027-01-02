use huxflux_git::Git;
use huxflux_vcs::{Home, VersionControl};
use tokio::fs;

use crate::support::{git, place};

#[tokio::test]
async fn any_folder_of_a_repository_leads_to_it() {
    let place = place().await;
    let repository = place.repository.canonicalize().unwrap();
    let deep = repository.join("a/b");
    fs::create_dir_all(&deep).await.unwrap();
    let expected = Home {
        top: repository.clone(),
        repository: repository.clone(),
        address: None,
        line: Some("main".into()),
        is_main_line: true,
    };
    assert_eq!(Git.home(&deep).await.unwrap(), Some(expected.clone()));

    git(&repository, &["remote", "add", "fork", "https://me:secret@example.com/fork.git"]).await;
    git(&repository, &["remote", "add", "origin", "https://token@example.com/app.git"]).await;
    let worktree = repository.with_file_name("worktree");
    git(&repository, &["worktree", "add", "--quiet", "-b", "fix", worktree.to_str().unwrap()]).await;
    let found = Git.home(&worktree).await.unwrap().unwrap();
    let in_worktree = Home {
        top: worktree.clone(),
        address: Some("https://example.com/app.git".into()),
        line: Some("fix".into()),
        is_main_line: false,
        ..expected
    };
    assert_eq!(found, in_worktree, "without the password");
    git(&worktree, &["checkout", "--quiet", "--detach"]).await;
    assert_eq!(Git.home(&worktree).await.unwrap().unwrap().line, None);
}

#[tokio::test]
async fn other_folders_belong_to_none() {
    let folder = tempfile::tempdir().unwrap();
    assert_eq!(Git.home(folder.path()).await.unwrap(), None);
    assert_eq!(Git.home(&folder.path().join("gone")).await.unwrap(), None);
}

#[tokio::test]
async fn a_worktree_of_a_repository_without_files_is_used_itself() {
    let place = place().await;
    let bare = place.repository.with_file_name("bare.git");
    let from = place.repository.to_str().unwrap();
    git(&place.repository, &["clone", "--quiet", "--bare", from, bare.to_str().unwrap()]).await;
    let worktree = place.repository.canonicalize().unwrap().with_file_name("worktree");
    git(&bare, &["worktree", "add", "--quiet", worktree.to_str().unwrap(), "main"]).await;
    let found = Git.home(&worktree).await.unwrap().unwrap();
    assert_eq!((found.top, found.repository), (worktree.clone(), worktree));
}
