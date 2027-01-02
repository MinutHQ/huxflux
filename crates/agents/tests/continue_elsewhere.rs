use huxflux_agents::{NewAgent, continue_elsewhere, create_agent, leave_machine};
use huxflux_kernel::{AgentId, MachineId};
use huxflux_machines::{put_to_sleep, remove_machine, waiting_work};
use huxflux_policy::{Attempted, Caller};
use huxflux_protocol::{Outcome, PREPARE_WORKSPACE, PrepareWorkspace, START_TURN, WorkspacePrepared};
use huxflux_testkit::{Hub, Runner};
use huxflux_workspaces::{WorkspaceState, add_repository, workspace};

use crate::support::{
    as_agent, end, hub, load, new_agent, next_start, prepare, ready_agent, say, start, talk, working_agent,
};

async fn go_on(hub: &Hub, by: Caller, id: AgentId, on: MachineId) -> Result<(), &'static str> {
    hub.write(move |tx| continue_elsewhere(tx, by, id, on)).await.map_err(|error| error.code())
}

async fn leave(hub: &Hub, machine: MachineId) {
    let leave = move |tx: &mut huxflux_store::Tx<'_>| {
        put_to_sleep(tx, machine)?;
        let now = tx.now().as_millisecond();
        leave_machine(tx, machine, now + 1)
    };
    hub.write(leave).await.unwrap();
}

async fn state(hub: &Hub, id: AgentId) -> WorkspaceState {
    let place = load(hub, id).await.workspace;
    hub.read(move |connection| workspace(connection, place)).await.unwrap().state
}

/// The next runner of the same machine, on an empty disk.
async fn come_back(hub: &Hub, machine: MachineId) -> Runner {
    let code = hub.write(move |tx| huxflux_machines::create_machine_code(tx, machine)).await.unwrap();
    hub.write(move |tx| huxflux_machines::pair_machine(tx, code.reveal(), "x")).await.unwrap();
    hub.connect(machine).await
}

#[tokio::test]
async fn it_goes_on_with_its_conversation_after_its_machine_is_gone() {
    let hub = hub();
    let old = hub.pair().await;
    let add = |tx: &mut huxflux_store::Tx<'_>| {
        add_repository(tx, Caller::User, "app", Some("https://example.com/app.git"))
    };
    let new = NewAgent { repository: Some(hub.write(add).await.unwrap()), ..new_agent(old, "worker") };
    let created = hub.write(move |tx| create_agent(tx, Caller::User, new)).await.unwrap();
    let Attempted::Done(id) = created else { panic!("{created:?}") };
    let mut runner = hub.connect(old).await;
    prepare(&mut runner).await;
    talk(&hub, &mut runner, id, "one").await;
    let machine = hub.pair().await;
    assert_eq!(go_on(&hub, Caller::User, id, machine).await, Err("still_there"));

    say(&hub, id, "two").await;
    start(&mut runner, "two").await;
    say(&hub, id, "three").await;
    hub.write(move |tx| remove_machine(tx, Caller::User, old)).await.unwrap();
    assert_eq!(go_on(&hub, as_agent(id), id, machine).await, Err("user_only"));
    assert_eq!(go_on(&hub, Caller::User, id, old).await, Err("machine_not_found"));
    let place = load(&hub, id).await.workspace;
    go_on(&hub, Caller::User, id, machine).await.unwrap();
    let now = load(&hub, id).await;
    assert_eq!((now.workspace, now.machine), (place, machine), "what belongs to its workspace stays");
    let mut runner = hub.connect(machine).await;
    let (command, prepare) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    assert_eq!((prepare.from.is_some(), prepare.restore), (true, None), "nothing was saved");
    runner.done(command, &WorkspacePrepared { folder: "/w/2".into() }).await;
    // The turn that ran is lost, but not the message that waited.
    let (_, next) = next_start(&mut runner).await;
    assert_eq!(next.message.text, "three");
    assert_eq!((next.folder.as_str(), next.session, next.handover), ("/w/2", None, true));
    let left = hub.read(move |connection| waiting_work(connection, old)).await;
    assert!(!left.contains(&START_TURN.to_owned()), "{left:?}");
}

#[tokio::test]
async fn a_message_that_nobody_began_waits_for_the_new_place() {
    let hub = hub();
    let (id, mut runner) = ready_agent(&hub).await;
    let machine = load(&hub, id).await.machine;
    talk(&hub, &mut runner, id, "one").await;
    drop(runner);
    say(&hub, id, "two").await;
    let sql = "SELECT id FROM agents_turns WHERE state = 'starting'";
    let before =
        hub.read(move |connection| Ok(connection.query_row(sql, [], |row| row.get::<_, String>(0))?));
    let before = before.await.parse().unwrap();
    leave(&hub, machine).await;
    leave(&hub, machine).await;
    let mut runner = come_back(&hub, machine).await;
    prepare(&mut runner).await;
    let (_, next) = next_start(&mut runner).await;
    assert_eq!((next.message.text.as_str(), next.turn, next.handover), ("two", before, true));
    assert_eq!(runner.pending().await, [], "it comes once");
}

#[tokio::test]
async fn one_without_work_waits_and_wakes_nobody() {
    let hub = hub();
    let (id, mut runner) = ready_agent(&hub).await;
    let machine = load(&hub, id).await.machine;
    talk(&hub, &mut runner, id, "one").await;
    leave(&hub, machine).await;
    assert_eq!(state(&hub, id).await, WorkspaceState::Planned);
    assert_eq!(hub.read(move |connection| waiting_work(connection, machine)).await, [""; 0]);
    say(&hub, id, "two").await;
    assert_eq!(hub.read(move |connection| waiting_work(connection, machine)).await, [PREPARE_WORKSPACE]);
}

/// Some services say only after a start that the files of the last run are lost.
#[tokio::test]
async fn an_agent_that_works_with_the_new_files_is_left_alone() {
    let hub = hub();
    let before = hub.store.clock.now().as_millisecond();
    let (id, mut runner, turn) = working_agent(&hub).await;
    let machine = load(&hub, id).await.machine;
    hub.write(move |tx| leave_machine(tx, machine, before)).await.unwrap();
    assert_eq!(state(&hub, id).await, WorkspaceState::Ready);
    end(&mut runner, turn, Outcome::Finished).await;
    runner.pending().await;
    hub.write(move |tx| leave_machine(tx, machine, before)).await.unwrap();
    assert_eq!(state(&hub, id).await, WorkspaceState::Ready, "also between two messages");
    leave(&hub, machine).await;
    assert_eq!(state(&hub, id).await, WorkspaceState::Planned);
}
