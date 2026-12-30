//! Measures the budgets in `plans/002-server-architecture.md`. Run with
//! `cargo test --release -p huxflux-cli --test budgets -- --ignored --nocapture`.
#![cfg(target_os = "linux")]
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::print_stdout,
    reason = "a measurement that fails should stop here, and its numbers are for people"
)]

mod support;

use std::time::Duration;

use futures_util::{FutureExt, SinkExt, StreamExt, future::join_all};
use huxflux_kernel::{CommandId, EntryId, SpoolId, TurnId};
use huxflux_protocol::{
    COMMAND_DONE, Hello, HubMessage, PREPARE_WORKSPACE, PROTOCOL_VERSION, RunnerCommand, RunnerEvent,
    RunnerMessage, START_TURN, StartTurn, TURN_ENTRY, TURN_TEXT, TurnEntry, TurnStarted, TurnText,
    WorkspacePrepared,
};
use huxflux_testkit::Client;
use serde::Serialize;
use serde_json::json;
use support::{Computer, say};
use tokio::{
    net::TcpStream,
    time::{Instant, MissedTickBehavior, interval},
};
use tokio_tungstenite::{
    WebSocketStream, client_async,
    tungstenite::{Message, client::IntoClientRequest},
};

const MACHINES: usize = 10;
const AGENTS: usize = 20;
const PIECES_PER_SECOND: u32 = 20;
const LENGTH: Duration = Duration::from_secs(20);

/// Speaks the runner's side, so that only the hub is measured.
struct Machine {
    id: String,
    socket: WebSocketStream<TcpStream>,
    seq: u64,
}

impl Machine {
    async fn connect(computer: &Computer, client: &Client, name: &str) -> Self {
        let (id, token) = client.pair_machine(name).await;
        let mut request = format!("ws://{}/v1/runner", computer.address).into_client_request().unwrap();
        request.headers_mut().insert("Authorization", format!("Bearer {token}").parse().unwrap());
        let tcp = TcpStream::connect(computer.address).await.unwrap();
        tcp.set_nodelay(true).unwrap();
        let (socket, _) = client_async(request, tcp).await.unwrap();
        let mut machine = Self { id, socket, seq: 0 };
        let hello = Hello {
            protocol: PROTOCOL_VERSION,
            version: "test".into(),
            spool: SpoolId::generate(),
            newest_event: 0,
            capabilities: vec![],
        };
        machine.send(&RunnerMessage::Hello(hello)).await;
        machine
    }

    async fn send(&mut self, message: &RunnerMessage) {
        self.socket.send(Message::text(serde_json::to_string(message).unwrap())).await.unwrap();
    }

    async fn event(&mut self, kind: &str, command: Option<CommandId>, content: &impl Serialize) {
        self.seq += 1;
        let data = serde_json::to_value(content).unwrap();
        self.send(&RunnerMessage::Event(RunnerEvent { seq: self.seq, kind: kind.into(), command, data }))
            .await;
    }

    async fn command(&mut self, kind: &str) -> RunnerCommand {
        loop {
            let text = self.socket.next().await.unwrap().unwrap().into_text().unwrap();
            if let HubMessage::Command(command) = serde_json::from_str(&text).unwrap() {
                assert_eq!(command.kind, kind);
                return command;
            }
        }
    }

    /// Makes agents that are all in the middle of a turn.
    async fn agents(&mut self, client: &Client) -> Vec<(TurnId, EntryId)> {
        let mut agents = Vec::new();
        for _ in 0..AGENTS {
            let agent = support::agent(client, &self.id).await;
            let command = self.command(PREPARE_WORKSPACE).await.id;
            let prepared = WorkspacePrepared { folder: "/w".into(), line: None };
            self.event(COMMAND_DONE, Some(command), &prepared).await;
            say(client, &agent, "go").await;
            let command = self.command(START_TURN).await;
            let start: StartTurn = serde_json::from_value(command.data).unwrap();
            self.event(COMMAND_DONE, Some(command.id), &TurnStarted { session: None }).await;
            let (turn, id) = (start.turn, EntryId::generate());
            let entry = TurnEntry { turn, id, kind: "text".into(), content: json!({ "text": "" }) };
            self.event(TURN_ENTRY, None, &entry).await;
            agents.push((turn, id));
        }
        agents
    }

    /// Each piece says when it was sent.
    async fn stream(mut self, agents: Vec<(TurnId, EntryId)>, base: Instant) -> usize {
        let mut pieces =
            interval(Duration::from_secs(1) / PIECES_PER_SECOND / u32::try_from(AGENTS).unwrap());
        pieces.set_missed_tick_behavior(MissedTickBehavior::Burst);
        let (started, mut sent) = (Instant::now(), 0);
        for (turn, id) in agents.into_iter().cycle() {
            pieces.tick().await;
            if started.elapsed() > LENGTH {
                break;
            }
            let text = format!("{} and some words", base.elapsed().as_micros());
            self.event(TURN_TEXT, None, &TurnText { turn, id, text }).await;
            sent += 1;
            // The hub's messages must be read, or it would see a broken connection.
            while let Some(Some(Ok(message))) = self.socket.next().now_or_never() {
                if message.to_text().unwrap().contains("ping") {
                    self.send(&RunnerMessage::Pong).await;
                }
            }
        }
        // Stays connected, because a disconnect makes events too.
        tokio::spawn(async move { while self.socket.next().await.is_some() {} });
        sent
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "takes a minute and needs a quiet computer and a release build"]
async fn budgets() {
    let computer = Computer::new().await;
    let hub = computer.start(&["--log", "warn", "hub"]).await;
    let client = computer.client().await;
    let empty = memory(hub.id().unwrap()).await;
    let mut machines = Vec::new();
    for number in 0..MACHINES {
        let mut machine = Machine::connect(&computer, &client, &format!("machine {number}")).await;
        let agents = machine.agents(&client).await;
        machines.push((machine, agents));
    }

    let mut events = client.follow("?topics=agent").await;
    let base = Instant::now();
    let reading = tokio::spawn(async move {
        let mut waits = Vec::new();
        loop {
            let frame = events.next().await.unwrap();
            if frame.kind == "entry.text" {
                let text = frame.data["data"]["text"].as_str().unwrap();
                let sent: u128 = text.split(' ').next().unwrap().parse().unwrap();
                waits.push(base.elapsed().as_micros() - sent);
            } else if frame.kind == "agent.created" {
                return waits;
            }
        }
    });
    let sending = join_all(machines.into_iter().map(|(machine, agents)| machine.stream(agents, base)));
    let watching = async {
        let mut most = 0;
        for _ in 0..LENGTH.as_secs() {
            tokio::time::sleep(Duration::from_secs(1)).await;
            most = most.max(memory(hub.id().unwrap()).await);
        }
        most
    };
    let processor = processor_time(hub.id().unwrap()).await;
    let (sent, most) = tokio::join!(sending, watching);
    let processor = processor_time(hub.id().unwrap()).await - processor;
    let sent: usize = sent.into_iter().sum();
    // Ends the reading, after everything before it.
    let last = client.pair_machine("last").await.0;
    support::agent(&client, &last).await;
    let mut waits = reading.await.unwrap();
    assert_eq!(waits.len(), sent, "every piece arrives once");
    waits.sort_unstable();
    let at =
        |percent: usize| Duration::from_micros(u64::try_from(waits[(sent - 1) * percent / 100]).unwrap());
    println!(
        "{} agents, {} pieces per second",
        MACHINES * AGENTS,
        sent / usize::try_from(LENGTH.as_secs()).unwrap()
    );
    println!("event to client: median {:?}, 99% {:?}, slowest {:?}", at(50), at(99), at(100));
    println!("memory: {empty} MB empty, {most} MB at most; processor: {processor:.1} s in {LENGTH:?}");
    drop(hub);
    println!("start to first request, with that data: {:?}", first_request(&computer).await);
    println!("start to first request, empty: {:?}", first_request(&Computer::new().await).await);
}

/// The middle of five.
async fn first_request(computer: &Computer) -> Duration {
    let mut times = Vec::new();
    for _ in 0..5 {
        let started = Instant::now();
        let mut hub = computer.command(&["--log", "warn", "hub"]).spawn().unwrap();
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let health = format!("http://{}/v1/health", computer.address);
        while http.get(&health).send().await.is_err() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        times.push(started.elapsed());
        hub.kill().await.unwrap();
    }
    times.sort_unstable();
    times[2]
}

/// In MB.
async fn memory(process: u32) -> u64 {
    let status = tokio::fs::read_to_string(format!("/proc/{process}/status")).await.unwrap();
    let line = status.lines().find_map(|line| line.strip_prefix("VmRSS:")).unwrap();
    line.trim().trim_end_matches(" kB").parse::<u64>().unwrap() / 1024
}

/// In seconds.
async fn processor_time(process: u32) -> f64 {
    let stat = tokio::fs::read_to_string(format!("/proc/{process}/stat")).await.unwrap();
    let fields: Vec<&str> = stat.rsplit(')').next().unwrap().split_whitespace().collect();
    (fields[11].parse::<f64>().unwrap() + fields[12].parse::<f64>().unwrap()) / 100.0
}
