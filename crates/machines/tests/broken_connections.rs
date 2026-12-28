//! A runner whose connection breaks at any moment, and a hub that restarts on the same database.

#![expect(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "a failed test should stop here")]

mod support;

use huxflux_kernel::{CommandId, MachineId, SpoolId};
use huxflux_machines::{disconnect_all, send_command};
use huxflux_protocol::{COMMAND_DONE, HubMessage, RunnerEvent, RunnerMessage};
use support::{Hub, Link, hub_in};
use tempfile::TempDir;

/// What a runner keeps on disk.
struct Runner {
    spool: SpoolId,
    buffer: Vec<RunnerEvent>,
    newest: u64,
    carried_out: Vec<CommandId>,
}

impl Runner {
    fn record(&mut self, kind: &str, command: Option<CommandId>) {
        self.newest += 1;
        let data = serde_json::Value::Null;
        self.buffer.push(RunnerEvent { seq: self.newest, kind: kind.into(), command, data });
    }

    async fn connect(&self, hub: &Hub, machine: MachineId) -> (Link, u64) {
        hub.connect(machine, self.spool, self.newest).await
    }

    fn hear(&mut self, message: HubMessage) {
        match message {
            HubMessage::Command(command) if !self.carried_out.contains(&command.id) => {
                self.carried_out.push(command.id);
                self.record(COMMAND_DONE, Some(command.id));
            }
            HubMessage::Ack { last_event } => self.buffer.retain(|event| event.seq > last_event),
            _ => {}
        }
    }

    /// Returns the number of the last event sent.
    async fn send_after(&self, link: &Link, sent: u64, limit: usize) -> u64 {
        let mut last = sent;
        for event in self.buffer.iter().filter(|event| event.seq > sent).take(limit) {
            if link.sender.send(RunnerMessage::Event(event.clone())).await.is_err() {
                break;
            }
            last = event.seq;
        }
        last
    }
}

async fn restart(hub: Hub, directory: &TempDir) -> Hub {
    hub.stop.cancel();
    let hub = hub_in(directory.path());
    hub.write(disconnect_all).await.unwrap();
    hub
}

async fn play(seed: u64) {
    let mut random = fastrand::Rng::with_seed(seed);
    let directory = TempDir::new().unwrap();
    let mut hub = hub_in(directory.path());
    let (machine, _) = hub.pair("laptop").await;
    let mut runner = Runner { spool: SpoolId::generate(), buffer: vec![], newest: 0, carried_out: vec![] };
    let mut queued = Vec::new();
    for _ in 0..random.usize(3..8) {
        let (mut link, mut sent) = runner.connect(&hub, machine).await;
        for _ in 0..random.usize(0..12) {
            match random.u8(..4) {
                0 => {
                    let command = hub.write(move |tx| send_command(tx, machine, "work", true.into()));
                    queued.push(command.await.unwrap());
                }
                1 => runner.record("text", None),
                2 => sent = runner.send_after(&link, sent, random.usize(1..4)).await,
                _ => {
                    if let Ok(message) = link.receiver.try_recv() {
                        runner.hear(message);
                    }
                }
            }
        }
        match random.u8(..4) {
            0 => link.served.abort(),
            1 => hub = restart(hub, &directory).await,
            2 => drop(link),
            // The runner connects again before the hub notices that the old connection is gone.
            _ => drop(tokio::spawn(async move { link.ended().await })),
        }
    }

    let (mut link, mut sent) = runner.connect(&hub, machine).await;
    while !runner.buffer.is_empty() || runner.carried_out.len() < queued.len() {
        sent = runner.send_after(&link, sent, usize::MAX).await;
        runner.hear(link.hear().await);
    }
    let everything: Vec<u64> = (1..=runner.newest).collect();
    assert_eq!(hub.seen().await, everything, "each event once and in order, seed {seed}");
    assert_eq!(runner.carried_out, queued, "each command once and in order, seed {seed}");
    let waiting: Vec<String> = hub.rows("SELECT id FROM machines_commands").await;
    assert_eq!(waiting, [""; 0], "seed {seed}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_is_lost_or_done_twice() {
    for seed in 0..200 {
        play(seed).await;
    }
}
