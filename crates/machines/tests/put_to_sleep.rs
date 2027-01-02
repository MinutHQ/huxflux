use std::time::Duration;

use huxflux_kernel::SpoolId;
use huxflux_machines::{
    create_machine_code, machines, pair_machine, put_to_sleep, send_command, waiting_work,
};
use huxflux_protocol::{HubMessage, START_TURN};
use tokio::time::timeout;

use crate::support::hub;

#[tokio::test]
async fn its_commands_wait_for_a_new_runner_also_while_the_old_one_is_still_there() {
    let hub = hub();
    let (machine, _) = hub.pair("box").await;
    let (mut old, _) = hub.connect(machine, SpoolId::generate(), 0).await;
    hub.write(move |tx| put_to_sleep(tx, machine)).await.unwrap();
    let nothing = serde_json::Value::Null;
    let sent = hub.write(move |tx| send_command(tx, machine, START_TURN, nothing)).await.unwrap();
    // It only comes back, as after a short loss of its connection.
    let (mut again, _) = hub.connect(machine, SpoolId::generate(), 0).await;
    for link in [&mut old, &mut again] {
        let heard = timeout(Duration::from_millis(200), link.receiver.recv()).await;
        assert!(!matches!(heard, Ok(Some(HubMessage::Command(_)))), "{heard:?}");
    }
    let kinds = hub.store.read(move |connection| waiting_work(connection, machine)).await.unwrap();
    assert_eq!(kinds, [START_TURN]);
    assert!(hub.store.read(machines).await.unwrap()[0].asleep);

    let code = hub.write(move |tx| create_machine_code(tx, machine)).await.unwrap();
    assert!(hub.store.read(machines).await.unwrap()[0].asleep, "a code alone wakes nobody");
    hub.write(move |tx| pair_machine(tx, code.reveal(), "x")).await.unwrap();
    let (mut new, _) = hub.connect(machine, SpoolId::generate(), 0).await;
    let HubMessage::Command(command) = new.hear().await else { panic!("no command") };
    assert_eq!(command.id, sent);
    assert!(!hub.store.read(machines).await.unwrap()[0].asleep);
}
