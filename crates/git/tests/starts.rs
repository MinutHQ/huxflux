//! Where the work of a new workspace begins.

use crate::support::{commit_all, downloaded, from, git, head, place};
use huxflux_git::Git;
use huxflux_testkit::version_control::write;
use huxflux_vcs::VersionControl;

#[tokio::test]
async fn work_starts_from_the_newest_version_of_the_base() {
    let place = place().await;
    let copy = downloaded(&place).await;
    write(&place.repository, "theirs.txt", "x").await;
    let theirs = commit_all(&place.repository).await;
    Git.fetch(&copy, None).await.unwrap();
    let a = place.workspace("a");
    Git.create_workspace(&a, &from(&copy, "a", None)).await.unwrap();
    assert_eq!(head(&a).await, theirs, "not the local branch, which is older");

    git(&copy, &["reset", "--quiet", "--hard", "origin/main"]).await;
    let ours = commit_all(&copy).await;
    let b = place.workspace("b");
    Git.create_workspace(&b, &from(&copy, "b", Some("main"))).await.unwrap();
    assert_eq!(head(&b).await, ours, "local commits are included");

    let c = place.workspace("c");
    Git.create_workspace(&c, &from(&copy, "c", Some(&theirs))).await.unwrap();
    assert_eq!(head(&c).await, theirs);
    let missing = Git.create_workspace(&place.workspace("d"), &from(&copy, "d", Some("nope"))).await;
    assert_eq!(missing.unwrap_err().code(), "base_missing");
}

#[tokio::test]
async fn work_can_start_from_another_copy_of_the_repository() {
    let place = place().await;
    let copy = downloaded(&place).await;
    let upstream = place.repository.with_file_name("upstream");
    Git.download(&place.repository.to_string_lossy(), &upstream).await.unwrap();
    git(&upstream, &["checkout", "--quiet", "main"]).await;
    git(&copy, &["remote", "add", "upstream", &upstream.to_string_lossy()]).await;
    write(&upstream, "theirs.txt", "x").await;
    let theirs = commit_all(&upstream).await;

    Git.fetch(&copy, None).await.unwrap();
    let early = Git.create_workspace(&place.workspace("a"), &from(&copy, "a", Some("upstream/main"))).await;
    assert_eq!(early.unwrap_err().code(), "base_missing", "only what is needed is asked for");

    Git.fetch(&copy, Some("upstream/main")).await.unwrap();
    let a = place.workspace("a");
    Git.create_workspace(&a, &from(&copy, "a", Some("upstream/main"))).await.unwrap();
    assert_eq!(head(&a).await, theirs);

    write(&upstream, "later.txt", "x").await;
    let later = commit_all(&upstream).await;
    Git.fetch(&copy, Some("upstream/main")).await.unwrap();
    git(&a.folder, &["merge", "--quiet", "upstream/main"]).await;
    assert_eq!(head(&a).await, later);
    assert_eq!(place.changes(&a).await, [], "what came from there isn't the agent's work");
}
