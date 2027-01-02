use std::path::PathBuf;

use crate::{
    files::with_files_and,
    support::{Machine, add, remove, repository, wait_while},
};
use huxflux_agents::{NewAgent, NewCopy, copy_agent};
use huxflux_kernel::AgentId;
use huxflux_policy::Caller;
use huxflux_workspaces::WorkspaceState;
use tokio::fs;

async fn copied(machine: &Machine, agent: AgentId, new: NewCopy) -> (AgentId, PathBuf) {
    let copied = machine.hub.write(move |tx| copy_agent(tx, Caller::User, agent, new)).await.unwrap();
    let ready = wait_while(machine, copied, WorkspaceState::Preparing).await;
    assert_eq!(ready.failure, None);
    (copied, ready.folder.unwrap().into())
}

#[tokio::test]
async fn a_worker_is_copied_with_its_conversation_and_files() {
    let (machine, _) = with_files_and("forks", 0, |_| {}).await;
    let app = repository(machine.files.path().join("app")).await;
    let id = add(&machine, &app).await;
    let agent = machine.try_create(NewAgent { repository: Some(id), ..machine.new_agent() }).await;
    let folder = PathBuf::from(wait_while(&machine, agent, WorkspaceState::Preparing).await.folder.unwrap());
    machine.say(agent, "say one").await;
    machine.outcome(agent).await;
    fs::write(folder.join("a.txt"), "first").await.unwrap();
    let second = machine.say(agent, "say two").await;
    machine.outcome(agent).await;
    fs::write(folder.join("a.txt"), "second").await.unwrap();

    let then = NewCopy { before: Some(second), after: None, files: true, name: None };
    let (early, early_folder) = copied(&machine, agent, then).await;
    let (_, now_folder) = copied(&machine, agent, NewCopy { files: true, ..NewCopy::default() }).await;
    assert_eq!(fs::read_to_string(early_folder.join("a.txt")).await.unwrap(), "first");
    assert_eq!(fs::read_to_string(now_folder.join("a.txt")).await.unwrap(), "second");

    machine.say(early, "forked\nbefore").await;
    assert_eq!(machine.outcome(early).await, ("finished".into(), None));
    let heard = machine.texts(early).await.pop().unwrap();
    assert!(heard.starts_with("after-1"), "{heard}");
    let elsewhere = format!("still works in {}.", folder.display());
    assert!(heard.contains(&elsewhere) && !heard.contains("say one"), "it has read the rest: {heard}");

    remove(&machine, agent, true).await;
    machine.say(early, "say still here").await;
    assert_eq!(machine.outcome(early).await, ("finished".into(), None));
}
