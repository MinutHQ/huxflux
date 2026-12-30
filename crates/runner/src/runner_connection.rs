use std::{collections::VecDeque, time::Duration};

use huxflux_kernel::Result;
use huxflux_protocol::{Hello, HubMessage, PROTOCOL_VERSION, RunnerEvent, RunnerMessage};
use tokio::{
    sync::mpsc,
    time::{Instant, sleep_until, timeout},
};

use crate::{runner_buffer::Write, runner_commands::Runner};

/// The two directions of a connection. It is the same whichever side opened it.
pub struct Channel {
    pub incoming: mpsc::Receiver<HubMessage>,
    pub outgoing: mpsc::Sender<RunnerMessage>,
}

#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// For the hub's first message.
    pub patience: Duration,
    /// Must be longer than the hub's time between pings.
    pub silence: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self { patience: Duration::from_secs(10), silence: Duration::from_secs(45) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    Closed,
    Silent,
    /// Connecting again doesn't help until something is changed, such as an old version.
    Refused {
        code: String,
        message: String,
    },
}

impl Runner {
    /// Talks to the hub until the connection ends. Agents continue in between.
    pub async fn serve(&self, channel: Channel, timing: Timing) -> Result<Ended> {
        let Channel { mut incoming, outgoing } = channel;
        let mut newest = self.buffer().newest();
        let hello = Hello {
            protocol: PROTOCOL_VERSION,
            version: self.version().into(),
            spool: self.buffer().id(),
            newest_event: *newest.borrow(),
            capabilities: Vec::new(),
        };
        if outgoing.send(RunnerMessage::Hello(hello)).await.is_err() {
            return Ok(Ended::Closed);
        }
        let mut sent = match timeout(timing.patience, incoming.recv()).await {
            Ok(Some(HubMessage::Welcome { last_event })) => last_event,
            Ok(Some(HubMessage::Refused { code, message })) => return Ok(Ended::Refused { code, message }),
            Ok(_) => return Ok(Ended::Closed),
            Err(_) => return Ok(Ended::Silent),
        };
        self.buffer().acknowledge(sent).await?;
        self.buffer().add(Write::Running).await?;
        self.report_abilities().await?;

        let mut waiting: VecDeque<RunnerEvent> = VecDeque::new();
        let mut must_pong = false;
        let mut last_heard = Instant::now();
        loop {
            if waiting.is_empty() && *newest.borrow_and_update() > sent {
                waiting = self.buffer().events_after(sent).await?.into();
            }
            // Never waits for one direction only, or two full queues would block each other forever.
            tokio::select! {
                message = incoming.recv() => {
                    last_heard = Instant::now();
                    match message {
                        Some(HubMessage::Command(command)) => self.receive(command).await?,
                        Some(HubMessage::Ack { last_event }) => self.buffer().acknowledge(last_event).await?,
                        Some(HubMessage::Ping) => must_pong = true,
                        Some(HubMessage::Refused { code, message }) => {
                            return Ok(Ended::Refused { code, message });
                        }
                        Some(HubMessage::Welcome { .. }) => {}
                        None => return Ok(Ended::Closed),
                    }
                }
                place = outgoing.reserve(), if must_pong || !waiting.is_empty() => {
                    let Ok(place) = place else { return Ok(Ended::Closed) };
                    if must_pong {
                        must_pong = false;
                        place.send(RunnerMessage::Pong);
                    } else if let Some(event) = waiting.pop_front() {
                        sent = event.seq;
                        place.send(RunnerMessage::Event(event));
                    }
                }
                changed = newest.changed(), if waiting.is_empty() => changed?,
                () = sleep_until(last_heard + timing.silence) => return Ok(Ended::Silent),
            }
        }
    }
}
