use std::{sync::Arc, time::Duration};

use huxflux_kernel::{Error, ErrorKind, MachineId, Result};
use huxflux_protocol::{Event, HubMessage, RunnerEvent, RunnerMessage};
use huxflux_store::{Store, Tx};
use huxflux_web::Web;
use tokio::{
    sync::{broadcast::error::RecvError, mpsc},
    time::{Instant, MissedTickBehavior, interval, timeout},
};
use tokio_util::sync::CancellationToken;

use crate::{
    commands::{
        connect::connect,
        disconnect::disconnect,
        receive_events::{CONNECTION_ENDED, MACHINE_REMOVED, receive_events, skip_event},
    },
    machines_live::{Calls, Live},
    machines_store,
};

const MAX_BATCH: usize = 256;
const COMMANDS_AT_ONCE: u32 = 100;

/// Reacts to runners in the same transaction that marks their message as received.
pub trait Listener: Send + Sync + 'static {
    /// An error that isn't internal skips this event for good.
    fn received(&self, tx: &mut Tx<'_>, machine: MachineId, event: &RunnerEvent) -> Result<()>;
}

/// The two directions of a connection. It is the same whichever side opened it.
pub struct Channel {
    pub incoming: mpsc::Receiver<RunnerMessage>,
    pub outgoing: mpsc::Sender<HubMessage>,
}

#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// For the first message, and for a runner that doesn't read what we send.
    pub patience: Duration,
    pub ping: Duration,
    /// Must be longer than `ping`.
    pub silence: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            patience: Duration::from_secs(10),
            ping: Duration::from_secs(15),
            silence: Duration::from_secs(45),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    Closed,
    Silent,
    /// The machine connected again.
    Replaced,
    Removed,
    Refused(&'static str),
    Stopping,
}

struct Session {
    store: Store,
    listener: Arc<dyn Listener>,
    machine: MachineId,
    connection: u64,
    outgoing: mpsc::Sender<HubMessage>,
    timing: Timing,
    last_command: u64,
}

/// Serves one connection until it ends. The caller has already authenticated the machine. Whatever this waits for, it
/// ends at once when the machine is removed, and then the caller must send nothing that still waits in the channel.
pub async fn serve_runner(
    web: Web,
    listener: Arc<dyn Listener>,
    live: &Live,
    machine: MachineId,
    channel: Channel,
    timing: Timing,
) -> Result<Ended> {
    let removed = until_removed(web.store.clone(), machine);
    tokio::select! {
        biased;
        () = removed => Ok(Ended::Removed),
        ended = serve(web, listener, live, machine, channel, timing) => ended,
    }
}

/// Also if it can't be known.
async fn until_removed(store: Store, machine: MachineId) {
    // Before reading, so that nothing falls in between.
    let mut events = store.subscribe();
    let topic = format!("machine:{machine}");
    loop {
        let known = store.read(move |connection| machines_store::link(connection, machine)).await;
        if !matches!(known, Ok(Some(_))) {
            return;
        }
        loop {
            match events.recv().await {
                Ok(event) if event.topic == topic && event.kind == "machine.removed" => return,
                Ok(_) => {}
                Err(RecvError::Lagged(_)) => break,
                // The hub is stopping, which ends the connection in its own way.
                Err(RecvError::Closed) => return std::future::pending().await,
            }
        }
    }
}

async fn serve(
    web: Web,
    listener: Arc<dyn Listener>,
    live: &Live,
    machine: MachineId,
    channel: Channel,
    timing: Timing,
) -> Result<Ended> {
    let Web { store, stop, .. } = web;
    let Channel { mut incoming, outgoing } = channel;
    let hello = match timeout(timing.patience, incoming.recv()).await {
        Ok(Some(RunnerMessage::Hello(hello))) => hello,
        Ok(Some(_)) => return Ok(Ended::Refused("hello_expected")),
        Ok(None) => return Ok(Ended::Closed),
        Err(_) => return Ok(Ended::Silent),
    };
    // Before connecting, so that no command falls between reading the queue and listening.
    let events = store.subscribe();
    let opened = match store.write(move |tx| connect(tx, machine, &hello)).await {
        Ok(opened) => opened,
        Err(error) if error.kind() == ErrorKind::Internal => return Err(error),
        Err(error) => {
            let refused = HubMessage::Refused { code: error.code().into(), message: error.message().into() };
            outgoing.try_send(refused).ok();
            return Ok(Ended::Refused(error.code()));
        }
    };
    let connection = opened.connection;
    let mut session =
        Session { store: store.clone(), listener, machine, connection, outgoing, timing, last_command: 0 };
    let calls = live.connected(machine, connection, store.clock.now().as_millisecond());
    let ended = session.run(incoming, calls, events, opened.last_event, stop).await;
    store.write(move |tx| disconnect(tx, machine, connection)).await?;
    ended
}

impl Session {
    async fn run(
        &mut self,
        mut incoming: mpsc::Receiver<RunnerMessage>,
        mut calls: Calls,
        mut events: tokio::sync::broadcast::Receiver<Arc<Event>>,
        last_event: u64,
        stop: CancellationToken,
    ) -> Result<Ended> {
        let mut ended = self.send(HubMessage::Welcome { last_event }).await;
        if ended.is_none() {
            ended = self.send_waiting_commands().await?;
        }
        let mut ping = interval(self.timing.ping);
        ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut last_heard = Instant::now();
        let mut messages = Vec::with_capacity(MAX_BATCH);
        loop {
            if let Some(ended) = ended {
                return Ok(ended);
            }
            ended = tokio::select! {
                () = stop.cancelled() => Some(Ended::Stopping),
                count = incoming.recv_many(&mut messages, MAX_BATCH) => {
                    last_heard = Instant::now();
                    if count == 0 { Some(Ended::Closed) } else { self.receive(&mut messages, &mut calls).await? }
                }
                question = calls.next() => self.send(question).await,
                event = events.recv() => match event {
                    Ok(event) => self.react(&event).await?,
                    Err(RecvError::Lagged(_)) => self.send_waiting_commands().await?,
                    Err(RecvError::Closed) => Some(Ended::Stopping),
                },
                _ = ping.tick() => {
                    if last_heard.elapsed() > self.timing.silence {
                        Some(Ended::Silent)
                    } else {
                        self.send(HubMessage::Ping).await
                    }
                }
            };
        }
    }

    async fn receive(
        &mut self,
        messages: &mut Vec<RunnerMessage>,
        calls: &mut Calls,
    ) -> Result<Option<Ended>> {
        let events: Vec<RunnerEvent> = messages
            .drain(..)
            .filter_map(|message| match message {
                RunnerMessage::Event(event) => Some(event),
                RunnerMessage::Answer(answer) => {
                    calls.answered(answer);
                    None
                }
                RunnerMessage::Hello(_) | RunnerMessage::Pong => None,
            })
            .collect();
        if events.is_empty() {
            return Ok(None);
        }
        match self.save(events).await {
            Ok(last_event) => Ok(self.send(HubMessage::Ack { last_event }).await),
            Err(error) if error.code() == CONNECTION_ENDED => Ok(Some(Ended::Replaced)),
            Err(error) if error.code() == MACHINE_REMOVED => Ok(Some(Ended::Removed)),
            Err(error) => Err(error),
        }
    }

    /// Saves the batch at once. If the hub can't accept one of the events, only that one is skipped.
    async fn save(&self, events: Vec<RunnerEvent>) -> Result<u64> {
        match self.save_together(events.clone()).await {
            Err(error) if can_skip(&error) => {}
            result => return result,
        }
        let mut last = 0;
        for event in events {
            last = match self.save_together(vec![event.clone()]).await {
                Err(error) if can_skip(&error) => self.skip(event, error.code()).await?,
                result => result?,
            };
        }
        Ok(last)
    }

    async fn save_together(&self, events: Vec<RunnerEvent>) -> Result<u64> {
        let (listener, machine, connection) = (Arc::clone(&self.listener), self.machine, self.connection);
        self.store.write(move |tx| receive_events(tx, listener.as_ref(), machine, connection, &events)).await
    }

    async fn skip(&self, event: RunnerEvent, reason: &'static str) -> Result<u64> {
        let (machine, connection) = (self.machine, self.connection);
        self.store.write(move |tx| skip_event(tx, machine, connection, &event, reason)).await
    }

    async fn react(&mut self, event: &Event) -> Result<Option<Ended>> {
        if event.topic != format!("machine:{}", self.machine) {
            return Ok(None);
        }
        Ok(match event.kind.as_str() {
            "machine.command_queued" => self.send_waiting_commands().await?,
            "machine.connected" if newer_than(event, self.connection) => Some(Ended::Replaced),
            _ => None,
        })
    }

    async fn send_waiting_commands(&mut self) -> Result<Option<Ended>> {
        loop {
            let (machine, after) = (self.machine, self.last_command);
            let commands = self
                .store
                .read(move |connection| {
                    machines_store::waiting_commands(connection, machine, after, COMMANDS_AT_ONCE)
                })
                .await?;
            if commands.is_empty() {
                return Ok(None);
            }
            for (position, command) in commands {
                if let Some(ended) = self.send(HubMessage::Command(command)).await {
                    return Ok(Some(ended));
                }
                self.last_command = position;
            }
        }
    }

    async fn send(&self, message: HubMessage) -> Option<Ended> {
        match timeout(self.timing.patience, self.outgoing.send(message)).await {
            Ok(Ok(())) => None,
            Ok(Err(_)) => Some(Ended::Closed),
            Err(_) => Some(Ended::Silent),
        }
    }
}

fn newer_than(event: &Event, connection: u64) -> bool {
    event.data.get("connection").and_then(serde_json::Value::as_u64) > Some(connection)
}

fn can_skip(error: &Error) -> bool {
    error.kind() != ErrorKind::Internal && ![CONNECTION_ENDED, MACHINE_REMOVED].contains(&error.code())
}
