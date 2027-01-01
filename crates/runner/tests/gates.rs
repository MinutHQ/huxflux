use std::{path::PathBuf, time::Duration};

use crate::support::{Machine, SOON, git, remove, wait_while, with_repository};
use huxflux_agents::{Activity, NewAgent};
use huxflux_kernel::{AgentId, RepositoryId, TaskId};
use huxflux_policy::{Attempted, Caller::User};
use huxflux_protocol::{CommandGate, GateResult};
use huxflux_tasks::{
    Assignee, Check, CheckState, Gate, NewTask, assign_task, check_task, close_task, create_task, task,
};
use huxflux_workspaces::WorkspaceState;
use tokio::{
    fs,
    time::{sleep, timeout},
};

struct Work {
    agent: AgentId,
    folder: PathBuf,
}

async fn worker(machine: &Machine, repository: Option<RepositoryId>) -> Work {
    let agent = machine.try_create(NewAgent { repository, ..machine.new_agent() }).await;
    let workspace = wait_while(machine, agent, WorkspaceState::Preparing).await;
    Work { agent, folder: workspace.folder.unwrap().into() }
}

fn gate(name: &str, command: &str, seconds: u32) -> Gate {
    Gate::Command(CommandGate { name: name.into(), command: command.into(), seconds })
}

/// Reports a new task with these gates finished.
async fn begin(machine: &Machine, agent: AgentId, gates: Vec<Gate>) -> TaskId {
    let start = move |tx: &mut huxflux_store::Tx<'_>| {
        let id = create_task(tx, User, NewTask { title: "x".into(), gates, ..NewTask::default() })?;
        assert!(matches!(
            assign_task(tx, User, id, Assignee::Agent { agent }, |_, _| Ok(()))?,
            Attempted::Done(_)
        ));
        check_task(tx, User, id)?;
        Ok(id)
    };
    machine.hub.write(start).await.unwrap()
}

async fn ended(machine: &Machine, id: TaskId) -> Check {
    let waiting = async {
        loop {
            let details = machine.hub.read(move |connection| task(connection, id)).await;
            let check = details.task.check.unwrap();
            if check.state != CheckState::Running {
                return check;
            }
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, waiting).await.unwrap()
}

async fn check(machine: &Machine, agent: AgentId, gates: Vec<Gate>) -> Check {
    let id = begin(machine, agent, gates).await;
    let check = ended(machine, id).await;
    machine.hub.write(move |tx| close_task(tx, User, id).or(Ok(()))).await.unwrap();
    check
}

pub(crate) async fn wait_for(file: PathBuf) {
    let waiting = async {
        while !fs::try_exists(&file).await.unwrap() {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, waiting).await.unwrap();
}

pub(crate) async fn until_gone(process: &str) {
    let gone = async {
        while fs::read_to_string(format!("/proc/{process}/stat"))
            .await
            .is_ok_and(|stat| !stat.contains(") Z "))
        {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, gone).await.unwrap();
}

#[tokio::test]
async fn gates_run_in_the_workers_folder_until_one_fails() {
    let (machine, _, repository) = with_repository().await;
    let Work { agent, folder } = worker(&machine, Some(repository)).await;
    let head = git(&folder, &["rev-parse", "HEAD"]).await;
    let passed = check(&machine, agent, vec![gate("read", "cat a.txt; echo why >&2", 60)]).await;
    assert_eq!((passed.state, passed.revision.as_deref()), (CheckState::Passed, Some(head.as_str())));
    assert!(passed.results[0].output.contains('a') && passed.results[0].output.contains("why"));

    let gates = vec![gate("one", "true", 60), gate("two", "echo no; exit 3", 60), gate("three", "true", 60)];
    let failed = check(&machine, agent, gates).await;
    let two = GateResult {
        name: "two".into(),
        passed: false,
        exit: Some(3),
        timed_out: false,
        output: "no".into(),
    };
    assert_eq!((failed.state, failed.results.len(), &failed.results[1]), (CheckState::Failed, 2, &two));
}

#[tokio::test]
async fn work_counts_only_if_it_is_saved_and_stays_the_same() {
    let (machine, _, repository) = with_repository().await;
    let Work { agent, folder } = worker(&machine, Some(repository)).await;
    let changed = check(&machine, agent, vec![gate("write", "echo x > made.txt", 60)]).await;
    assert_eq!((changed.state, changed.revision), (CheckState::Failed, None));
    assert!(changed.problem.unwrap().starts_with("Files changed"));
    let unsaved = check(&machine, agent, vec![gate("never", "true", 60)]).await;
    assert_eq!((unsaved.state, unsaved.results.len()), (CheckState::Failed, 0));

    git(&folder, &["add", "--all"]).await;
    git(&folder, &["commit", "--quiet", "--message", "made"]).await;
    let head = git(&folder, &["rev-parse", "HEAD"]).await;
    let only_revision = check(&machine, agent, vec![]).await;
    assert_eq!((only_revision.state, only_revision.revision), (CheckState::Review, Some(head)));
}

#[tokio::test]
async fn a_folder_without_version_control_can_be_checked_too() {
    let machine = Machine::start("reads-prose", |_| {}).await;
    let Work { agent, .. } = worker(&machine, None).await;
    let made = check(&machine, agent, vec![gate("write", "echo x > made.txt", 60)]).await;
    assert_eq!((made.state, made.revision), (CheckState::Passed, None));
}

#[tokio::test]
async fn a_command_ends_in_time_with_everything_it_started() {
    let machine = Machine::start("reads-prose", |_| {}).await;
    let Work { agent, folder } = worker(&machine, None).await;
    let slow = "sleep 300 & echo $! > pid; echo begun; wait";
    let late = check(&machine, agent, vec![gate("slow", slow, 1)]).await;
    let result = &late.results[0];
    assert_eq!(
        (result.passed, result.exit, result.timed_out, result.output.as_str()),
        (false, None, true, "begun")
    );
    let left = check(&machine, agent, vec![gate("leaves", "sleep 300 & echo $! > pid2", 60)]).await;
    assert_eq!(left.state, CheckState::Passed, "it doesn't wait for what is left running");
    for file in ["pid", "pid2"] {
        let pid = fs::read_to_string(folder.join(file)).await.unwrap();
        let gone = async {
            // A process that has ended can stay in the list until it is collected.
            while fs::read_to_string(format!("/proc/{}/stat", pid.trim()))
                .await
                .is_ok_and(|stat| !stat.contains(") Z "))
            {
                sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(SOON, gone).await.unwrap();
    }
}

#[tokio::test]
async fn only_the_end_of_a_long_output_is_kept() {
    let machine = Machine::start("reads-prose", |_| {}).await;
    let Work { agent, .. } = worker(&machine, None).await;
    let much = "i=0; while [ $i -lt 5000 ]; do echo line $i; i=$((i+1)); done; exit 1";
    let output = check(&machine, agent, vec![gate("much", much, 60)]).await.results.remove(0).output;
    assert!(output.len() <= 4000 && output.ends_with("line 4999"), "{}", output.len());
}

#[tokio::test]
async fn a_restart_in_between_only_repeats_the_check() {
    let mut machine = Machine::start("reads-prose", |_| {}).await;
    let Work { agent, folder } = worker(&machine, None).await;
    let once = "test -e begun && exit 0; touch begun; sleep 300";
    let id = begin(&machine, agent, vec![gate("tests", once, 600)]).await;
    wait_for(folder.join("begun")).await;
    machine.restart().await;
    assert_eq!(ended(&machine, id).await.state, CheckState::Passed);
}

#[tokio::test]
async fn removing_the_workspace_ends_its_check() {
    let machine = Machine::start("reads-prose", |_| {}).await;
    let Work { agent, folder } = worker(&machine, None).await;
    let id = begin(&machine, agent, vec![gate("slow", "touch begun; sleep 300", 600)]).await;
    wait_for(folder.join("begun")).await;
    // A workspace with a running turn is not removed.
    machine.until_activity(agent, Activity::Idle).await;
    assert_eq!(remove(&machine, agent, true).await.state, WorkspaceState::Removed);
    let check = ended(&machine, id).await;
    assert_eq!(
        (check.state, check.problem.as_deref()),
        (CheckState::Failed, Some("The workspace is being removed."))
    );
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn checks_have_the_limits_of_the_worker() {
    let machine = crate::limits::limited(|_| {}).await;
    let Work { agent, folder } = worker(&machine, None).await;
    let (secret, marker) = (machine.files.path().join("secret"), machine.files.path().join("marker"));
    let command = format!("touch in; touch {}; test ! -e {}", marker.display(), secret.display());
    let done = check(&machine, agent, vec![gate("look", &command, 60)]).await;
    assert_eq!(done.state, CheckState::Passed, "{done:?}");
    assert!(folder.join("in").exists() && !marker.exists());

    let slow = "sleep 300 & echo $! > pid; echo begun; wait";
    let late = check(&machine, agent, vec![gate("slow", slow, 1)]).await;
    assert!(late.results[0].timed_out && late.results[0].output.ends_with("begun"), "{late:?}");
}

/// The hub sends the command again after a restart. The old work going on would disturb the new.
#[tokio::test]
async fn work_ends_with_the_runner() {
    let (mut machine, _, repository) = with_repository().await;
    let Work { agent, folder } = worker(&machine, Some(repository)).await;
    begin(
        &machine,
        agent,
        vec![gate("long", "echo $$ > ../shell.new; mv ../shell.new ../shell; exec sleep 300", 600)],
    )
    .await;
    let shell = folder.parent().unwrap().join("shell");
    wait_for(shell.clone()).await;
    machine.shut_down().await;
    until_gone(fs::read_to_string(shell).await.unwrap().trim()).await;
}
