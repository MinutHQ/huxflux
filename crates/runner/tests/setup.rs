//! The setup script of a repository, from a new workspace to the first message.

use std::path::PathBuf;

use huxflux_agents::NewAgent;
use huxflux_kernel::{AgentId, WorkspaceId};
use huxflux_policy::Caller::User;
use huxflux_protocol::{LIST_TERMINALS, ListTerminals, Terminal};
use huxflux_workspaces::{Setup, SetupScript, SetupState, WorkspaceState, set_setup_script, setup};
use tokio::{
    fs,
    time::{Duration, sleep, timeout},
};

use crate::support::{Machine, SOON, wait_while, with_repository};

struct Work {
    agent: AgentId,
    workspace: WorkspaceId,
    folder: PathBuf,
}

async fn begin(machine: &Machine, repository: huxflux_kernel::RepositoryId, script: String) -> Work {
    let script = SetupScript { script, wait: true };
    machine.hub.write(move |tx| set_setup_script(tx, User, repository, script)).await.unwrap();
    let agent = machine.try_create(NewAgent { repository: Some(repository), ..machine.new_agent() }).await;
    machine.say(agent, "hello").await;
    let workspace = wait_while(machine, agent, WorkspaceState::Preparing).await;
    Work { agent, workspace: workspace.id, folder: workspace.folder.unwrap().into() }
}

async fn ended(machine: &Machine, workspace: WorkspaceId) -> Setup {
    let waiting = async {
        loop {
            let last = machine.hub.read(move |connection| setup(connection, workspace)).await;
            if let Some(setup) = last.filter(|setup| setup.state != SetupState::Running) {
                return setup;
            }
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, waiting).await.unwrap()
}

#[tokio::test]
async fn it_has_ended_before_the_agent_begins_and_can_be_read_afterwards() {
    let (machine, _, repository) = with_repository().await;
    let gate = machine.files.path().join("gate");
    let script = format!(
        "echo wait$((1 + 1)); while ! test -f {}; do sleep 0.01; done; pwd > made; echo å$((1 + 1)); exit 3",
        gate.display()
    );
    let Work { agent, workspace, folder } = begin(&machine, repository, script).await;
    let content = ListTerminals { workspace: Some(workspace) };
    let shown = async {
        loop {
            let all: Vec<Terminal> =
                machine.hub.live.ask(machine.id, LIST_TERMINALS, &content, SOON).await.unwrap();
            if let [one] = all.as_slice() {
                return one.clone();
            }
            sleep(Duration::from_millis(5)).await;
        }
    };
    let terminal = timeout(SOON, shown).await.unwrap();
    assert_eq!((terminal.title.as_str(), terminal.ended), ("Setup", None));
    assert_eq!(machine.texts(agent).await, Vec::<String>::new());

    fs::write(gate, "").await.unwrap();
    let setup = ended(&machine, workspace).await;
    assert_eq!((setup.state, setup.exit, setup.terminal), (SetupState::Failed, Some(3), terminal.id));
    assert!(setup.output.contains("wait2") && setup.output.contains("å2"), "{}", setup.output);
    assert_eq!(fs::read_to_string(folder.join("made")).await.unwrap().trim(), folder.to_str().unwrap());
    machine.outcome(agent).await;
}

#[tokio::test]
async fn it_starts_over_if_the_machine_restarts() {
    let (mut machine, _, repository) = with_repository().await;
    let (runs, gate) = (machine.files.path().join("runs"), machine.files.path().join("gate"));
    let script =
        format!("echo run >> {}; while ! test -f {}; do sleep 0.01; done", runs.display(), gate.display());
    let Work { agent, workspace, .. } = begin(&machine, repository, script).await;
    let begun = async {
        while !fs::try_exists(&runs).await.unwrap() {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, begun).await.unwrap();
    machine.restart().await;
    fs::write(gate, "").await.unwrap();
    assert_eq!(ended(&machine, workspace).await.state, SetupState::Done);
    assert_eq!(fs::read_to_string(runs).await.unwrap(), "run\nrun\n");
    machine.outcome(agent).await;
}
