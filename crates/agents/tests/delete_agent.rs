use crate::support::{
    as_agent, create, end, hub, lead, load, prepare, ready_agent, said, say, send, talk, upload,
    working_agent,
};
use huxflux_agents::{
    Delivery, NewAttachment, NewMessage, agents, delete_agent, last_turns, pin_agent, restore_agent,
    send_message,
};
use huxflux_files::Who;
use huxflux_kernel::{AgentId, CommandId, EntryId, Result};
use huxflux_machines::remove_machine;
use huxflux_policy::Caller::User;
use huxflux_protocol::{Outcome, REMOVE_WORKSPACE, RemoveWorkspace, STOP_TURN, StopTurn};
use huxflux_testkit::{Hub, Runner};

async fn delete(hub: &Hub, id: AgentId, discard_changes: bool) -> Result<()> {
    hub.write(move |tx| delete_agent(tx, User, id, discard_changes)).await
}

async fn removal(runner: &mut Runner) -> (CommandId, RemoveWorkspace) {
    runner.expect(REMOVE_WORKSPACE).await
}

async fn is_listed(hub: &Hub, id: AgentId) -> bool {
    hub.read(agents).await.iter().any(|agent| agent.id == id)
}

/// A file that nothing uses is deleted a day later.
async fn uses_a_file(hub: &Hub, message: EntryId) -> bool {
    hub.read(move |connection| {
        let sql = "SELECT EXISTS (SELECT 1 FROM files_uses WHERE used_by = ?1)";
        Ok(connection.query_row(sql, [message.to_string()], |row| row.get(0))?)
    })
    .await
}

#[tokio::test]
async fn everything_that_was_said_goes_with_the_workspace() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    talk(&hub, &mut runner, agent, "a secret plan").await;
    let hash = upload(&hub, b"picture", Who::User).await;
    let file = NewAttachment { hash, name: "a.png".into() };
    let new = NewMessage { files: vec![file], ..NewMessage::default() };
    let message = hub.write(move |tx| send_message(tx, User, agent, new)).await.unwrap();
    hub.write(move |tx| pin_agent(tx, User, agent, true)).await.unwrap();
    assert!(uses_a_file(&hub, message).await);

    delete(&hub, agent, false).await.unwrap();
    assert!(load(&hub, agent).await.is_deleting);
    let (command, start) = crate::support::next_start(&mut runner).await;
    runner.expect::<StopTurn>(STOP_TURN).await;
    runner.done(command, &huxflux_protocol::TurnStarted { session: None }).await;
    end(&mut runner, start.turn, Outcome::Stopped).await;
    let (command, remove) = removal(&mut runner).await;
    assert!(!remove.discard_changes);
    assert!(!said(&hub, agent).await.is_empty(), "nothing goes before its machine has agreed");
    runner.done(command, &()).await;

    assert!(!is_listed(&hub, agent).await);
    assert_eq!(said(&hub, agent).await, Vec::<String>::new());
    assert_eq!(hub.read(last_turns).await, []);
    assert!(!uses_a_file(&hub, message).await);
    assert_eq!(hub.events_about(&format!("agent:{agent}")).await, ["agent.deleted"]);
    let left = load(&hub, agent).await;
    assert_eq!((left.name.as_str(), left.pinned_at_ms), ("Deleted chat", None));
    let refused = send(&hub, User, agent, "hello?", Delivery::NextTurn).await;
    assert_eq!(refused.unwrap_err().code(), "agent_not_found");
}

#[tokio::test]
async fn it_waits_until_nothing_runs() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    delete(&hub, agent, true).await.unwrap();
    runner.expect::<StopTurn>(STOP_TURN).await;
    assert!(runner.pending().await.is_empty(), "not while its turn runs");
    for refused in [
        hub.write(move |tx| restore_agent(tx, User, agent)).await,
        send(&hub, User, agent, "wait", Delivery::NextTurn).await.map(drop),
    ] {
        assert_eq!(refused.unwrap_err().code(), "being_deleted");
    }
    end(&mut runner, turn, Outcome::Stopped).await;
    let (command, remove) = removal(&mut runner).await;
    assert!(remove.discard_changes);
    delete(&hub, agent, true).await.unwrap();
    assert!(runner.pending().await.is_empty(), "asking again changes nothing");
    runner.done(command, &()).await;
    assert!(!is_listed(&hub, agent).await);
}

#[tokio::test]
async fn with_unfinished_work_it_stays_in_the_archive_until_the_user_gives_that_up() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    talk(&hub, &mut runner, agent, "one").await;
    delete(&hub, agent, false).await.unwrap();
    let (command, _) = removal(&mut runner).await;
    runner.fail(command, "unsaved_changes").await;
    let kept = load(&hub, agent).await;
    assert!(!kept.is_deleting && kept.archived_at_ms.is_some());
    assert_eq!(said(&hub, agent).await.len(), 2);
    let events = hub.events_about(&format!("agent:{agent}")).await;
    assert_eq!(events.last().map(String::as_str), Some("agent.deleting_failed"));

    delete(&hub, agent, true).await.unwrap();
    let (command, remove) = removal(&mut runner).await;
    assert!(remove.discard_changes);
    runner.done(command, &()).await;
    assert!(!is_listed(&hub, agent).await);
}

#[tokio::test]
async fn one_whose_machine_is_gone_goes_at_once_also_if_it_began_before() {
    let hub = hub();
    let (agent, runner) = ready_agent(&hub).await;
    let machine = load(&hub, agent).await.machine;
    let other = create(&hub, User, machine).await;
    drop(runner);
    delete(&hub, agent, false).await.unwrap();
    assert!(is_listed(&hub, agent).await, "its machine is only off");
    hub.write(move |tx| remove_machine(tx, User, machine)).await.unwrap();
    for id in [agent, other] {
        delete(&hub, id, false).await.unwrap();
        assert!(!is_listed(&hub, id).await);
    }
}

#[tokio::test]
async fn its_workers_stay_and_only_the_user_can_delete() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let leader = lead(&hub, agent).await;
    let machine = load(&hub, agent).await.machine;
    let worker = create(&hub, leader, machine).await;
    prepare(&mut runner).await;
    let refused = hub.write(move |tx| delete_agent(tx, leader, worker, true)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    assert_eq!(as_agent(agent), leader);

    delete(&hub, agent, false).await.unwrap();
    let (command, _) = removal(&mut runner).await;
    runner.done(command, &()).await;
    assert!(is_listed(&hub, worker).await && !is_listed(&hub, agent).await);
    say(&hub, worker, "go on").await;
    assert_eq!(delete(&hub, agent, false).await.unwrap_err().code(), "agent_not_found");
}
