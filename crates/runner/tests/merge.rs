use std::path::PathBuf;

use crate::support::{SOON, git, wait_while, with_repository};
use huxflux_agents::NewAgent;
use huxflux_policy::{Attempted, Caller};
use huxflux_workspaces::{MergeState, NewMerge, WorkspaceState, merge_work, merges};
use tokio::{
    fs,
    time::{sleep, timeout},
};

#[tokio::test]
async fn finished_work_gets_into_another_line() {
    let (machine, repository, id) = with_repository().await;
    let agent = machine.try_create(NewAgent { repository: Some(id), ..machine.new_agent() }).await;
    let workspace = wait_while(&machine, agent, WorkspaceState::Preparing).await;
    let folder = PathBuf::from(workspace.folder.unwrap());
    fs::write(folder.join("new.txt"), "x").await.unwrap();
    git(&folder, &["add", "--all"]).await;
    git(&folder, &["commit", "--quiet", "--message", "new"]).await;
    let new = NewMerge { into: "together".into(), revision: None, start: Some("main".into()) };
    let id = workspace.id;
    let started = machine.hub.write(move |tx| merge_work(tx, Caller::User, id, new, vec![])).await;
    assert!(matches!(started, Ok(Attempted::Done(_))));
    let ended = async {
        loop {
            let merge = machine.hub.read(move |connection| merges(connection, id)).await.remove(0);
            if merge.state != MergeState::Merging {
                return merge;
            }
            sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    let merge = timeout(SOON, ended).await.unwrap();
    let together = git(&repository, &["rev-parse", "together"]).await;
    assert_eq!((merge.state, merge.revision, merge.failure), (MergeState::Merged, Some(together), None));
}
