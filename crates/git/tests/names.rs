//! A branch gets a better name only while nobody can know the old one.

use crate::support::{commit_all, downloaded, from, git, line, place};
use huxflux_git::Git;
use huxflux_testkit::version_control::Place;
use huxflux_vcs::{VersionControl, Workspace};

/// A workspace of a repository that was downloaded, so that it can publish.
async fn workspace(place: &Place<Git>) -> Workspace {
    let (copy, workspace) = (downloaded(place).await, place.workspace("a"));
    Git.create_workspace(&workspace, &from(&copy, "me/a", None)).await.unwrap();
    commit_all(&workspace.folder).await;
    workspace
}

#[tokio::test]
async fn a_published_branch_keeps_its_name() {
    for push in [
        vec!["origin", "me/a"],
        vec!["--set-upstream", "origin", "me/a"],
        // Someone may review it under the other name.
        vec!["origin", "me/a:other"],
    ] {
        let place = place().await;
        let workspace = workspace(&place).await;
        git(&workspace.folder, &[&["push", "--quiet"], push.as_slice()].concat()).await;
        assert_eq!(Git.rename_line(&workspace, "me/b").await.unwrap(), None, "{push:?}");
        assert_eq!(line(&workspace).await.0.as_deref(), Some("me/a"));
    }
}

#[tokio::test]
async fn a_branch_that_someone_else_named_or_opened_is_left_alone() {
    let place = place().await;
    let workspace = workspace(&place).await;
    git(&workspace.folder, &["branch", "-m", "mine"]).await;
    assert_eq!(Git.rename_line(&workspace, "me/b").await.unwrap(), None);
    git(&workspace.folder, &["switch", "--quiet", "--create", "me/a"]).await;
    git(&workspace.folder, &["checkout", "--quiet", "--detach"]).await;
    assert_eq!(Git.rename_line(&workspace, "me/b").await.unwrap(), None);
    assert_eq!(git(&workspace.folder, &["branch", "--list", "me/b"]).await, "");

    let own = Workspace { folder: place.repository.clone(), notes: place.workspace("own").notes };
    Git.use_folder(&own, None).await.unwrap();
    assert_eq!(Git.rename_line(&own, "me/b").await.unwrap(), None, "the user's own folder");
}

#[tokio::test]
async fn names_that_are_taken_anywhere_get_a_number() {
    let place = place().await;
    git(&place.repository, &["branch", "me/there"]).await;
    let workspace = workspace(&place).await;
    git(&workspace.folder, &["branch", "deep/er"]).await;
    for (wanted, name) in [("me/there", "me/there-2"), ("ME/A", "ME/A-2"), ("deep", "deep-2"), ("new", "new")]
    {
        assert_eq!(Git.free_line(&workspace.folder, wanted).await.unwrap(), name);
    }
    assert_eq!(Git.rename_line(&workspace, "a..b").await.unwrap_err().code(), "invalid_line");
    assert_eq!(Git.rename_line(&workspace, "me/there").await.unwrap().as_deref(), Some("me/there-2"));
}

#[tokio::test]
async fn an_unused_branch_is_removed_under_its_new_name() {
    let place = place().await;
    let workspace = place.create("a").await;
    Git.rename_line(&workspace, "better").await.unwrap();
    Git.remove_workspace(&workspace, false).await.unwrap();
    assert_eq!(git(&place.repository, &["branch", "--list", "better"]).await, "");
}
