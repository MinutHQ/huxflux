use std::path::{Path, PathBuf};

use crate::{
    files::with_files_and,
    support::{Machine, SOON, add, repository, wait_while, workspace_of},
};
use huxflux_agents::{Activity, NewAgent, go_back, open_version, points, versions};
use huxflux_kernel::{AgentId, EntryId, VersionId};
use huxflux_policy::Caller;
use huxflux_workspaces::WorkspaceState;
use tokio::{fs, time::timeout};

async fn working(quirks: &str) -> (Machine, AgentId, PathBuf) {
    let machine = Machine::start(quirks, |_| {}).await;
    let folder = repository(machine.files.path().join("app")).await;
    let id = add(&machine, &folder).await;
    let agent = machine.try_create(NewAgent { repository: Some(id), ..machine.new_agent() }).await;
    let ready = wait_while(&machine, agent, WorkspaceState::Preparing).await;
    (machine, agent, ready.folder.unwrap().into())
}

async fn back(machine: &Machine, agent: AgentId, to: EntryId, files: bool) -> VersionId {
    let went = machine.hub.write(move |tx| go_back(tx, Caller::User, agent, to, files)).await;
    went.unwrap().unwrap()
}

async fn arrived(machine: &Machine, agent: AgentId) {
    machine.until_activity(agent, Activity::Idle).await;
}

async fn read(folder: &Path, file: &str) -> Option<String> {
    fs::read_to_string(folder.join(file)).await.ok()
}

#[tokio::test]
async fn files_and_conversation_go_back_together_and_return() {
    let (machine, agent, folder) = working("forks").await;
    machine.say(agent, "say one").await;
    machine.outcome(agent).await;
    fs::write(folder.join("a.txt"), "by the user").await.unwrap();
    let second = machine.say(agent, "say two").await;
    machine.outcome(agent).await;
    fs::write(folder.join("a.txt"), "by the agent").await.unwrap();
    fs::write(folder.join("new.txt"), "also by the agent").await.unwrap();

    let old = back(&machine, agent, second, true).await;
    arrived(&machine, agent).await;
    assert_eq!(read(&folder, "a.txt").await.unwrap(), "by the user");
    assert_eq!(read(&folder, "new.txt").await, None);
    assert_eq!(machine.texts(agent).await, ["say one", "one"]);
    machine.say(agent, "forked").await;
    machine.outcome(agent).await;
    assert_eq!(
        machine.texts(agent).await.last().unwrap(),
        "after-1",
        "it goes on from the end of the first turn"
    );

    let open = move |tx: &mut huxflux_store::Tx<'_>| open_version(tx, Caller::User, agent, old, true);
    machine.hub.write(open).await.unwrap();
    arrived(&machine, agent).await;
    assert_eq!(read(&folder, "a.txt").await.unwrap(), "by the agent");
    assert_eq!(read(&folder, "new.txt").await.unwrap(), "also by the agent");
    assert_eq!(machine.texts(agent).await, ["say one", "one", "say two", "two"]);
}

#[tokio::test]
async fn an_agent_that_forgot_the_moment_reads_the_conversation() {
    let (machine, _) = with_files_and("forks,forgets", 0, |_| {}).await;
    let agent = machine.agent().await;
    machine.say(agent, "say one").await;
    machine.outcome(agent).await;
    let second = machine.say(agent, "say two").await;
    machine.outcome(agent).await;
    back(&machine, agent, second, false).await;
    machine.say(agent, "before").await;
    assert_eq!(machine.outcome(agent).await, ("finished".into(), None));
    let heard = machine.texts(agent).await.pop().unwrap();
    assert!(heard.contains("say one") && !heard.contains("two"), "{heard}");
}

#[tokio::test]
async fn going_back_while_the_machine_restarts_happens_once() {
    let (mut machine, agent, folder) = working("forks").await;
    let first = machine.say(agent, "say one").await;
    machine.outcome(agent).await;
    fs::write(folder.join("a.txt"), "changed").await.unwrap();
    let old = back(&machine, agent, first, true).await;
    machine.restart().await;
    arrived(&machine, agent).await;
    assert_eq!(read(&folder, "a.txt").await.unwrap(), "a\n");
    let kept = machine.hub.read(move |connection| versions(connection, agent)).await;
    assert_eq!(kept.iter().map(|version| version.id).collect::<Vec<_>>(), [old]);
    let open = move |tx: &mut huxflux_store::Tx<'_>| open_version(tx, Caller::User, agent, old, true);
    machine.hub.write(open).await.unwrap();
    arrived(&machine, agent).await;
    assert_eq!(read(&folder, "a.txt").await.unwrap(), "changed");
}

#[tokio::test]
async fn without_version_control_only_the_conversation_goes_back() {
    let machine = Machine::start("forks", |_| {}).await;
    let agent = machine.agent().await;
    let first = machine.say(agent, "say one").await;
    timeout(SOON, machine.outcome(agent)).await.unwrap();
    let listed = machine.hub.read(move |connection| points(connection, agent)).await;
    assert!(listed.iter().all(|point| point.message == first && !point.files));
    assert!(workspace_of(&machine, agent).await.folder.is_some());
}
