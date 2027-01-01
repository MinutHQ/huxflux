use std::{sync::Arc, time::Duration};

use crate::support::{Recorder, event, hello, hub};
use axum::Router;
use futures_util::{SinkExt, StreamExt};
use huxflux_kernel::{AgentId, SpoolId};
use huxflux_machines::{Ended, Timing, authenticate, remove_machine, runner_routes, send_command};
use huxflux_policy::{Caller, Subject};
use huxflux_protocol::RunnerMessage;
use huxflux_web::Web;
use tokio::{
    net::{TcpListener, TcpSocket},
    time::{sleep, timeout},
};
use tokio_tungstenite::{
    client_async,
    tungstenite::{Message, client::IntoClientRequest},
};

#[tokio::test]
async fn a_removed_machine_is_cut_off() {
    let hub = hub();
    let (machine, token) = hub.pair("laptop").await;
    let (link, _) = hub.connect(machine, SpoolId::generate(), 0).await;
    let agent = Caller::Agent(Subject { agent: AgentId::generate(), project: None });
    let refused = hub.write(move |tx| remove_machine(tx, agent, machine)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");

    hub.write(move |tx| remove_machine(tx, Caller::User, machine)).await.unwrap();
    assert_eq!(link.ended().await.unwrap(), Ended::Removed);
    let login = hub.store.read(move |connection| authenticate(connection, &token)).await;
    assert_eq!(login.unwrap_err().code(), "unknown_machine");
    let again = hub.write(move |tx| remove_machine(tx, Caller::User, machine)).await;
    assert_eq!(again.unwrap_err().code(), "machine_not_found");
}

#[tokio::test]
async fn a_removed_machine_is_cut_off_before_it_says_anything() {
    let mut hub = hub();
    hub.timing.patience = Duration::from_secs(2);
    let (machine, _) = hub.pair("laptop").await;
    let link = hub.open(machine);
    tokio::task::yield_now().await;
    hub.write(move |tx| remove_machine(tx, Caller::User, machine)).await.unwrap();
    assert_eq!(link.ended().await.unwrap(), Ended::Removed);
}

#[tokio::test]
async fn what_a_removed_machine_still_sends_is_not_saved() {
    let hub = hub();
    let (machine, _) = hub.pair("laptop").await;
    let (link, _) = hub.connect(machine, SpoolId::generate(), 0).await;
    hub.write(move |tx| remove_machine(tx, Caller::User, machine)).await.unwrap();
    for seq in 1..=20 {
        link.sender.try_send(event(seq, "test.event")).ok();
    }
    assert_eq!(link.ended().await.unwrap(), Ended::Removed);
    assert_eq!(hub.seen().await, Vec::<u64>::new());
}

/// Its event can arrive before the news that it was removed. Here, that news never comes.
#[tokio::test]
async fn an_event_that_overtakes_the_news_does_not_look_like_a_new_connection() {
    let hub = hub();
    let (machine, _) = hub.pair("laptop").await;
    let (link, _) = hub.connect(machine, SpoolId::generate(), 0).await;
    let delete = "DELETE FROM machines WHERE id = ?1";
    hub.write(move |tx| Ok(tx.connection().execute(delete, [machine.to_string()])?)).await.unwrap();
    link.sender.try_send(event(1, "test.event")).unwrap();
    assert_eq!(link.ended().await.unwrap(), Ended::Removed);
    assert_eq!(hub.seen().await, Vec::<u64>::new());
}

#[tokio::test]
async fn a_machine_that_reads_nothing_is_cut_off_at_once_too() {
    let mut hub = hub();
    hub.timing.patience = Duration::from_mins(1);
    let (machine, _) = hub.pair("laptop").await;
    let (link, _) = hub.connect(machine, SpoolId::generate(), 0).await;
    // More than the connection holds, so the hub waits for room.
    for _ in 0..80 {
        hub.write(move |tx| send_command(tx, machine, "start_turn", true.into())).await.unwrap();
    }
    timeout(Duration::from_secs(5), async {
        while link.receiver.len() < link.receiver.max_capacity() {
            sleep(Duration::from_millis(2)).await;
        }
    })
    .await
    .unwrap();
    hub.write(move |tx| remove_machine(tx, Caller::User, machine)).await.unwrap();
    assert_eq!(timeout(Duration::from_secs(5), link.ended()).await.unwrap().unwrap(), Ended::Removed);
}

/// What the network holds already can't be taken back, but the hub adds nothing from its queue.
#[tokio::test]
async fn work_that_waits_for_a_removed_machine_never_leaves_the_hub() {
    const COMMANDS: usize = 200;
    let hub = hub();
    let (machine, token) = hub.pair("laptop").await;
    let web = Web { stop: hub.stop.clone(), ..Web::new(hub.store.clone()) };
    let routes = runner_routes(Arc::new(Recorder), hub.live.clone(), Timing::default());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app: Router = routes.with_state(web);
    tokio::spawn(async move { axum::serve(listener, app).await });

    let socket = TcpSocket::new_v4().unwrap();
    socket.set_recv_buffer_size(16 * 1024).unwrap();
    let mut request = format!("ws://{address}/v1/runner").into_client_request().unwrap();
    request.headers_mut().insert("authorization", format!("Bearer {token}").parse().unwrap());
    let (mut runner, _) = client_async(request, socket.connect(address).await.unwrap()).await.unwrap();
    let hello = serde_json::to_string(&RunnerMessage::Hello(hello(SpoolId::generate(), 0))).unwrap();
    runner.send(Message::text(hello)).await.unwrap();
    assert!(runner.next().await.unwrap().unwrap().to_text().unwrap().contains("welcome"));

    let prompt = "x".repeat(100_000);
    for _ in 0..COMMANDS {
        let data = serde_json::json!({ "text": prompt });
        hub.write(move |tx| send_command(tx, machine, "start_turn", data)).await.unwrap();
    }
    // Until nothing more fits into the network.
    sleep(Duration::from_millis(300)).await;
    hub.write(move |tx| remove_machine(tx, Caller::User, machine)).await.unwrap();
    sleep(Duration::from_millis(300)).await;
    let mut got = 0;
    let reading = async {
        while let Some(Ok(message)) = runner.next().await {
            got += usize::from(message.is_text());
        }
    };
    timeout(Duration::from_secs(5), reading).await.expect("the hub ends the connection");
    assert!(got < COMMANDS / 2, "{got} of {COMMANDS} arrived after the removal");
}
