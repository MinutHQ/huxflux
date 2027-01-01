//! What new work starts from.

use crate::{
    connection::Link,
    support::{Process, git, repository, setup},
};
use huxflux_kernel::{CommandId, RepositoryId, WorkspaceId};
use huxflux_protocol::{
    COMMAND_DONE, PREPARE_WORKSPACE, PrepareWorkspace, RepositorySource, WorkspacePrepared,
};
use std::path::PathBuf;
use tempfile::TempDir;

#[tokio::test]
async fn the_newest_work_is_only_left_out_if_the_user_wants_that_and_the_base_is_there() {
    let home = TempDir::new().unwrap();
    let origin = repository(home.path().join("origin")).await;
    let process = Process::start(setup(home.path(), ""));
    let (mut link, _) = Link::greet(&process.runner, 0).await;
    let id = RepositoryId::generate();
    let source = |without_fetch| RepositorySource {
        id,
        url: Some(origin.to_str().unwrap().into()),
        folder: None,
        without_fetch,
    };
    let mut number = 0;
    let mut start = async |without_fetch, base: Option<&str>, from: Option<&str>| {
        number += 1;
        let prepare = PrepareWorkspace {
            workspace: WorkspaceId::generate(),
            repository: Some(source(without_fetch)),
            line: Some(format!("line-{number}")),
            base: base.map(Into::into),
            from: from.map(Into::into),
            direct: false,
            copy: None,
            restore: None,
        };
        link.command(CommandId::generate(), PREPARE_WORKSPACE, &prepare).await;
        let done: WorkspacePrepared = link.next(COMMAND_DONE).await.content().unwrap();
        git(&PathBuf::from(done.folder), &["rev-parse", "HEAD"]).await.trim().to_owned()
    };
    let newest = async |name: &str| {
        git(&origin, &["commit", "--quiet", "--allow-empty", "--message", name]).await;
        git(&origin, &["rev-parse", "HEAD"]).await.trim().to_owned()
    };
    let first = newest("first").await;
    assert_eq!(start(true, None, None).await, first, "it is downloaded all the same");
    let second = newest("second").await;
    assert_eq!(start(true, None, None).await, first);
    git(&origin, &["branch", "later"]).await;
    assert_eq!(start(true, Some("later"), None).await, second, "a base that isn't here yet");
    let third = newest("third").await;
    assert_eq!(start(true, None, None).await, second);
    assert_eq!(start(false, None, None).await, third);
    let fourth = newest("fourth").await;
    git(&origin, &["branch", "earlier"]).await;
    assert_eq!(start(true, None, Some("earlier")).await, fourth, "work that goes on");
}
