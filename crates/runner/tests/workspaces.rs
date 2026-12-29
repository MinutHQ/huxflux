#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "a failed test should stop here"
)]

mod support;

use std::path::{Path, PathBuf};

use huxflux_agents::{NewAgent, agent};
use huxflux_kernel::{AgentId, RepositoryId};
use huxflux_policy::Caller;
use huxflux_workspaces::{
    Workspace, WorkspaceState, add_repository, remove_workspace, set_repository_folder, workspace,
};
use support::{Machine, git, repository};
use tokio::fs;

huxflux_testkit::fake_agent!();

async fn with_repository() -> (Machine, PathBuf, RepositoryId) {
    let machine = Machine::start("", |_| {}).await;
    let folder = repository(machine.files.path().join("app")).await;
    let id = machine.hub.write(|tx| add_repository(tx, Caller::User, "app", None)).await.unwrap();
    let (at, path) = (machine.id, folder.to_str().unwrap().to_owned());
    machine.hub.write(move |tx| set_repository_folder(tx, Caller::User, id, at, &path)).await.unwrap();
    (machine, folder, id)
}

async fn workspace_of(machine: &Machine, id: AgentId) -> Workspace {
    let read = move |connection: &rusqlite::Connection| {
        let agent = agent(connection, id)?;
        Ok(workspace(connection, agent.workspace)?.unwrap())
    };
    machine.hub.read(read).await
}

async fn wait_while(machine: &Machine, id: AgentId, state: WorkspaceState) -> Workspace {
    let waiting = async {
        loop {
            let workspace = workspace_of(machine, id).await;
            if workspace.state != state {
                return workspace;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(support::SOON, waiting).await.unwrap()
}

async fn remove(machine: &Machine, id: AgentId, discard: bool) -> Workspace {
    let workspace = workspace_of(machine, id).await.id;
    machine.hub.write(move |tx| remove_workspace(tx, Caller::User, workspace, discard)).await.unwrap();
    wait_while(machine, id, WorkspaceState::Removing).await
}

async fn exists(path: &Path) -> bool {
    fs::try_exists(path).await.unwrap()
}

#[tokio::test]
async fn each_agent_gets_its_own_branch_and_folder() {
    let (machine, folder, repository) = with_repository().await;
    let new = || NewAgent { repository: Some(repository), ..machine.new_agent() };
    let (one, two) = (machine.try_create(new()).await, machine.try_create(new()).await);
    let mut places = Vec::new();
    for id in [one, two] {
        let ready = wait_while(&machine, id, WorkspaceState::Preparing).await;
        assert_eq!((ready.state, ready.failure), (WorkspaceState::Ready, None));
        let place = PathBuf::from(ready.folder.unwrap());
        assert_eq!(git(&place, &["branch", "--show-current"]).await, ready.line.unwrap());
        assert!(exists(&place.join("a.txt")).await);
        places.push(place);
    }
    assert_ne!(places[0], places[1]);
    machine.say(one, "folder").await;
    machine.outcome(one).await;
    let real = fs::canonicalize(&places[0]).await.unwrap();
    assert_eq!(machine.texts(one).await[1], real.to_str().unwrap());

    fs::write(places[0].join("new.txt"), "work").await.unwrap();
    let kept = remove(&machine, one, false).await;
    assert_eq!((kept.state, kept.failure.unwrap().code), (WorkspaceState::Ready, "unsaved_changes".into()));
    assert_eq!(remove(&machine, one, true).await.state, WorkspaceState::Removed);
    assert!(!exists(&places[0]).await && exists(&places[1]).await && exists(&folder).await);
}

#[tokio::test]
async fn an_agent_can_work_in_the_users_own_folder() {
    let (machine, folder, repository) = with_repository().await;
    let new = NewAgent { repository: Some(repository), direct: true, ..machine.new_agent() };
    let id = machine.try_create(new).await;
    let ready = wait_while(&machine, id, WorkspaceState::Preparing).await;
    assert_eq!(ready.folder.as_deref(), folder.to_str());
    assert_eq!(ready.line.as_deref(), Some("main"), "the branch that is open there");
    assert_eq!(remove(&machine, id, true).await.state, WorkspaceState::Removed);
    assert!(exists(&folder.join("a.txt")).await, "the user's files are never deleted");
}

#[tokio::test]
async fn without_a_repository_it_is_an_empty_folder() {
    let mut machine = Machine::start("", |_| {}).await;
    let id = machine.agent().await;
    let ready = wait_while(&machine, id, WorkspaceState::Preparing).await;
    let folder = PathBuf::from(ready.folder.unwrap());
    assert!(fs::read_dir(&folder).await.unwrap().next_entry().await.unwrap().is_none());
    machine.restart().await;
    assert_eq!(remove(&machine, id, false).await.state, WorkspaceState::Removed);
    assert!(!exists(&folder).await, "it is remembered after a restart");
}

#[tokio::test]
async fn a_folder_that_is_gone_is_explained() {
    let (machine, folder, repository) = with_repository().await;
    fs::remove_dir_all(&folder).await.unwrap();
    let id = machine.try_create(NewAgent { repository: Some(repository), ..machine.new_agent() }).await;
    let failed = wait_while(&machine, id, WorkspaceState::Preparing).await;
    assert_eq!(failed.failure.unwrap().code, "repository_missing");
}
