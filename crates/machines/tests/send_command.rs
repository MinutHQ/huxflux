#![expect(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "a failed test should stop here")]

mod support;

use huxflux_kernel::{CommandId, Error, MachineId, SpoolId};
use huxflux_machines::send_command;
use huxflux_protocol::{COMMAND_DONE, HubMessage, RunnerEvent, RunnerMessage};
use support::{Hub, Link, hub};

async fn queue(hub: &Hub, machine: MachineId) -> CommandId {
    let data = serde_json::json!({ "text": "hi" });
    hub.write(move |tx| send_command(tx, machine, "start_turn", data)).await.unwrap()
}

async fn next_command(link: &mut Link) -> CommandId {
    match link.hear().await {
        HubMessage::Command(command) => command.id,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn it_waits_for_the_machine_and_is_sent_until_done() {
    let hub = hub();
    let ((machine, _), spool) = (hub.pair("laptop").await, SpoolId::generate());
    let first = queue(&hub, machine).await;
    let (mut link, _) = hub.connect(machine, spool, 0).await;
    assert_eq!(next_command(&mut link).await, first);
    let second = queue(&hub, machine).await;
    assert_eq!(next_command(&mut link).await, second);

    let done = RunnerEvent { seq: 1, kind: COMMAND_DONE.into(), command: Some(first), data: true.into() };
    link.say(RunnerMessage::Event(done)).await;
    assert_eq!(link.hear().await, HubMessage::Ack { last_event: 1 });

    let (mut link, _) = hub.connect(machine, spool, 1).await;
    assert_eq!(next_command(&mut link).await, second, "the first is done, the second is sent again");
}

#[tokio::test]
async fn it_is_not_sent_when_the_change_it_belongs_to_fails() {
    let hub = hub();
    let (machine, _) = hub.pair("laptop").await;
    let failed = hub.write(move |tx| {
        send_command(tx, machine, "start_turn", serde_json::Value::Null)?;
        Err::<(), _>(Error::conflict("agent_busy", ""))
    });
    failed.await.unwrap_err();
    let real = queue(&hub, machine).await;
    let (mut link, _) = hub.connect(machine, SpoolId::generate(), 0).await;
    assert_eq!(next_command(&mut link).await, real);
}

#[tokio::test]
async fn an_unknown_machine_is_an_error() {
    let unknown = MachineId::generate();
    let sent = hub().write(move |tx| send_command(tx, unknown, "x", serde_json::Value::Null)).await;
    assert_eq!(sent.unwrap_err().code(), "machine_not_found");
}
