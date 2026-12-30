use std::{collections::VecDeque, time::Duration};

use huxflux_kernel::Result;
use huxflux_protocol::{
    Failure, Hello, HubMessage, LiveAnswer, LiveQuestion, PROTOCOL_VERSION, RunnerEvent, RunnerMessage,
};
use tokio::{
    sync::mpsc,
    task::JoinSet,
    time::{Instant, sleep_until, timeout},
};

use crate::{runner_buffer::Write, runner_commands::Runner, runner_live::QUESTIONS_AT_ONCE};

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

/// What waits to be sent.
#[derive(Default)]
struct Outbox {
    must_pong: bool,
    answers: VecDeque<LiveAnswer>,
    events: VecDeque<RunnerEvent>,
    /// The newest event that was sent on this connection.
    sent: u64,
}

impl Outbox {
    fn is_empty(&self) -> bool {
        !self.must_pong && self.answers.is_empty() && self.events.is_empty()
    }

    /// Answers go before events, because somebody waits for them.
    fn next(&mut self) -> Option<RunnerMessage> {
        if std::mem::take(&mut self.must_pong) {
            return Some(RunnerMessage::Pong);
        }
        if let Some(answer) = self.answers.pop_front() {
            return Some(RunnerMessage::Answer(answer));
        }
        let event = self.events.pop_front()?;
        self.sent = event.seq;
        Some(RunnerMessage::Event(event))
    }
}

/// They end with the connection, because nobody waits for them any more.
#[derive(Default)]
struct Questions(JoinSet<LiveAnswer>);

impl Questions {
    fn ask(&mut self, runner: &Runner, question: LiveQuestion, outbox: &mut Outbox) {
        if self.0.len() + outbox.answers.len() < QUESTIONS_AT_ONCE {
            self.0.spawn(runner.clone().answer(question));
            return;
        }
        let message = "This machine is answering too many questions already. Try again.".into();
        let failure = Some(Failure { code: "too_many_questions".into(), message });
        outbox.answers.push_back(LiveAnswer { id: question.id, data: serde_json::Value::Null, failure });
    }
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
        let sent = match timeout(timing.patience, incoming.recv()).await {
            Ok(Some(HubMessage::Welcome { last_event })) => last_event,
            Ok(Some(HubMessage::Refused { code, message })) => return Ok(Ended::Refused { code, message }),
            Ok(_) => return Ok(Ended::Closed),
            Err(_) => return Ok(Ended::Silent),
        };
        let mut outbox = Outbox { sent, ..Outbox::default() };
        self.buffer().acknowledge(sent).await?;
        self.buffer().add(Write::Running).await?;
        self.report_abilities().await?;

        let mut questions = Questions::default();
        let mut last_heard = Instant::now();
        loop {
            if outbox.events.is_empty() && *newest.borrow_and_update() > outbox.sent {
                outbox.events = self.buffer().events_after(outbox.sent).await?.into();
            }
            // Never waits for one direction only, or two full queues would block each other forever.
            tokio::select! {
                message = incoming.recv() => {
                    last_heard = Instant::now();
                    match message {
                        Some(HubMessage::Command(command)) => self.receive(command).await?,
                        Some(HubMessage::Ask(question)) => questions.ask(self, question, &mut outbox),
                        Some(HubMessage::Ack { last_event }) => self.buffer().acknowledge(last_event).await?,
                        Some(HubMessage::Ping) => outbox.must_pong = true,
                        Some(HubMessage::Refused { code, message }) => {
                            return Ok(Ended::Refused { code, message });
                        }
                        Some(HubMessage::Welcome { .. }) => {}
                        None => return Ok(Ended::Closed),
                    }
                }
                place = outgoing.reserve(), if !outbox.is_empty() => {
                    let Ok(place) = place else { return Ok(Ended::Closed) };
                    if let Some(message) = outbox.next() {
                        place.send(message);
                    }
                }
                // Without an answer if it crashed, and then the hub stops waiting after a while.
                Some(answer) = questions.0.join_next() => outbox.answers.extend(answer.ok()),
                changed = newest.changed(), if outbox.events.is_empty() => changed?,
                () = sleep_until(last_heard + timing.silence) => return Ok(Ended::Silent),
            }
        }
    }
}
