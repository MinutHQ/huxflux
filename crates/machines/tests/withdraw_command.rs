use huxflux_kernel::SpoolId;
use huxflux_machines::{send_command, waiting_work, withdraw_command};
use huxflux_protocol::{HubMessage, START_TURN, STOP_TURN};

use crate::support::hub;

#[tokio::test]
async fn a_runner_that_comes_later_never_gets_it() {
    let hub = hub();
    let (machine, _) = hub.pair("box").await;
    let (other, _) = hub.pair("other").await;
    let nothing = || serde_json::Value::Null;
    let gone = hub.write(move |tx| send_command(tx, machine, START_TURN, nothing())).await.unwrap();
    let kept = hub.write(move |tx| send_command(tx, machine, STOP_TURN, nothing())).await.unwrap();
    hub.write(move |tx| withdraw_command(tx, other, kept)).await.unwrap();
    hub.write(move |tx| withdraw_command(tx, machine, gone)).await.unwrap();
    let left = hub.store.read(move |connection| waiting_work(connection, machine)).await.unwrap();
    assert_eq!(left, [STOP_TURN], "only its own, and only this one");
    let (mut runner, _) = hub.connect(machine, SpoolId::generate(), 0).await;
    let HubMessage::Command(command) = runner.hear().await else { panic!("no command") };
    assert_eq!(command.id, kept);
}
