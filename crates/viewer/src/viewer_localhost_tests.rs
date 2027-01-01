//! The device's side, with a hub that says what the test wants.

use std::{
    io,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use bytes::Bytes;
use futures_util::{StreamExt, stream::unfold};
use serde_json::{Value, json};
use tokio::{io::AsyncReadExt, net::TcpStream};

use super::*;

const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Hub {
    told: Mutex<Vec<mpsc::Sender<String>>>,
    passed: Mutex<Vec<String>>,
    is_away: AtomicBool,
}

#[async_trait::async_trait]
impl Way for Hub {
    async fn follow(&self, _: Value) -> Result<Told, Refusal> {
        if self.is_away.load(Ordering::Relaxed) {
            return Err(lost());
        }
        let (tell, told) = mpsc::channel::<String>(8);
        self.told.lock().unwrap().push(tell);
        let next =
            |mut told: mpsc::Receiver<String>| async { Some((Ok(Bytes::from(told.recv().await?)), told)) };
        Ok(unfold(told, next).boxed())
    }

    async fn pass(&self, path: &str, mut local: Local) -> io::Result<()> {
        self.passed.lock().unwrap().push(path.into());
        local.to.write(b"hello").await?;
        if path.contains("lcl_broken") {
            Err(io::ErrorKind::BrokenPipe.into())
        } else {
            local.to.finish().await
        }
    }
}

impl Hub {
    /// Over the newest connection.
    async fn tell(&self, kind: &str, data: Value) {
        let last = self.told.lock().unwrap().last().unwrap().clone();
        last.send(format!("event: {kind}\ndata: {data}\n\n")).await.unwrap();
    }

    async fn ports(&self, ports: &[(u16, &str)]) {
        let all: Vec<_> =
            ports.iter().map(|(port, reach)| json!({ "port": port, "name": "x", "reach": reach })).collect();
        self.tell("ports", json!({ "ports": all, "problem": null })).await;
    }
}

async fn start(chosen: Chosen, id: &str) -> (Arc<Hub>, Localhost) {
    let hub = Arc::new(Hub::default());
    let used = localhost(Arc::clone(&hub) as _, WorkspaceId::generate(), chosen);
    connected(&hub, 1).await;
    hub.tell("on", json!({ "id": id, "place": null })).await;
    (hub, used)
}

async fn connected(hub: &Hub, times: usize) {
    let waiting = async {
        while hub.told.lock().unwrap().len() < times {
            tokio::task::yield_now().await;
        }
    };
    timeout(PATIENCE, waiting).await.unwrap();
}

async fn until(used: &Localhost, fits: impl Fn(&LocalhostState) -> bool) -> LocalhostState {
    let mut state = used.state();
    while !fits(&state) {
        state = timeout(PATIENCE, used.next(&state))
            .await
            .unwrap_or_else(|_| panic!("{:?}", used.state()))
            .unwrap();
    }
    state
}

async fn free_ports(count: usize) -> Vec<u16> {
    let mut held = Vec::new();
    for _ in 0..count {
        held.push(TcpListener::bind("127.0.0.1:0").await.unwrap());
    }
    held.iter().map(|one| one.local_addr().unwrap().port()).collect()
}

#[tokio::test]
async fn ports_open_and_close_with_the_servers() {
    let ports = free_ports(2).await;
    let (hub, used) = start(Chosen::All, "lcl_1").await;
    hub.ports(&[(ports[0], "closed")]).await;
    until(&used, |state| state.ports.len() == 1).await;
    hub.ports(&[(ports[0], "closed"), (ports[1], "this_computer")]).await;
    let state = until(&used, |state| state.ports.len() == 2).await;
    for port in &state.ports {
        assert_eq!(port.state, PortState::Forwarded { at: port.port }, "nobody showed that it is here");
        let mut heard = String::new();
        let mut stream = TcpStream::connect(("127.0.0.1", port.port)).await.unwrap();
        stream.read_to_string(&mut heard).await.unwrap();
        assert_eq!(heard, "hello");
    }
    let path = |port: u16| format!("/v1/localhost/lcl_1/ports/{port}/connections");
    assert_eq!(hub.passed.lock().unwrap().len(), 2);
    assert!(hub.passed.lock().unwrap().contains(&path(ports[1])));
    hub.ports(&[]).await;
    until(&used, |state| state.ports.is_empty()).await;
    assert!(TcpListener::bind(("127.0.0.1", ports[0])).await.is_ok());
}

#[tokio::test]
async fn an_agent_can_not_fill_the_device_with_ports() {
    let ports = free_ports(MOST_PORTS + 2).await;
    let (hub, used) = start(Chosen::All, "lcl_1").await;
    hub.ports(&ports.iter().map(|port| (*port, "closed")).collect::<Vec<_>>()).await;
    let state = until(&used, |state| !state.ports.is_empty()).await;
    let too_many = state.ports.iter().filter(|port| port.state == PortState::TooMany).count();
    assert_eq!(too_many, 2, "{state:?}");
}

#[tokio::test]
async fn a_taken_port_is_tried_again_only_when_the_user_says_so() {
    let theirs = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = theirs.local_addr().unwrap().port();
    let (hub, used) = start(Chosen::Only([port].into()), "lcl_1").await;
    hub.ports(&[(port, "closed")]).await;
    let is = |wanted: fn(&PortState) -> bool| {
        move |state: &LocalhostState| state.ports.first().is_some_and(|port| wanted(&port.state))
    };
    until(&used, is(|state| matches!(state, PortState::Taken { .. }))).await;
    // Their program restarts, and something else changes meanwhile.
    drop(theirs);
    let other = free_ports(1).await[0];
    hub.ports(&[(port, "closed"), (other, "closed")]).await;
    let state = until(&used, |state| state.ports.len() == 2).await;
    assert!(state.ports.iter().any(|one| matches!(one.state, PortState::Taken { at, .. } if at == port)));
    drop(TcpListener::bind(("127.0.0.1", port)).await.unwrap());
    used.put(port, port).await.unwrap();
    until(&used, |state| state.ports.iter().any(|one| one.state == PortState::Forwarded { at: port })).await;
}

#[tokio::test]
async fn what_breaks_off_never_looks_complete() {
    let port = free_ports(1).await[0];
    let (hub, used) = start(Chosen::All, "lcl_broken").await;
    hub.ports(&[(port, "closed")]).await;
    until(&used, |state| !state.ports.is_empty()).await;
    let mut heard = Vec::new();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    assert_eq!(stream.read_to_end(&mut heard).await.unwrap_err().kind(), io::ErrorKind::ConnectionReset);
}

#[tokio::test(start_paused = true)]
async fn a_hub_that_stays_away_keeps_no_ports() {
    let port = free_ports(1).await[0];
    let (hub, used) = start(Chosen::All, "lcl_1").await;
    hub.ports(&[(port, "closed")]).await;
    until(&used, |state| !state.ports.is_empty()).await;
    hub.is_away.store(true, Ordering::Relaxed);
    hub.told.lock().unwrap().clear();
    let (lost, mut state) = (Instant::now(), used.state());
    while !state.ports.is_empty() {
        state = used.next(&state).await.unwrap();
    }
    assert!(lost.elapsed() > KEPT && lost.elapsed() < KEPT * 2, "{:?}", lost.elapsed());
    assert!(TcpListener::bind(("127.0.0.1", port)).await.is_ok());
}

#[tokio::test]
async fn a_lost_connection_is_made_again_and_an_end_is_the_end() {
    let port = free_ports(1).await[0];
    let (hub, used) = start(Chosen::All, "lcl_1").await;
    hub.ports(&[(port, "closed")]).await;
    until(&used, |state| state.status == LocalhostStatus::On).await;
    hub.told.lock().unwrap().clear();
    let away = until(&used, |state| matches!(state.status, LocalhostStatus::Away { .. })).await;
    assert_eq!(away.ports[0].state, PortState::Forwarded { at: port });
    connected(&hub, 1).await;
    hub.tell("on", json!({ "id": "lcl_2", "place": null })).await;
    hub.ports(&[(port, "closed")]).await;
    until(&used, |state| state.status == LocalhostStatus::On).await;
    hub.tell("off", json!({ "reason": "workspace_gone" })).await;
    let off = until(&used, |state| matches!(state.status, LocalhostStatus::Off { .. })).await;
    assert!(matches!(&off.status, LocalhostStatus::Off { code, .. } if code == "workspace_gone"));
    assert!(off.ports.is_empty() && TcpListener::bind(("127.0.0.1", port)).await.is_ok());
    assert_eq!(used.next(&off).await.unwrap_err().code(), "localhost_off");
}
