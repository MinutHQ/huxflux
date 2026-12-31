use std::{collections::VecDeque, sync::Arc, time::Duration};

use huxflux_kernel::{CommandId, MachineId, SpoolId};
use huxflux_machines::{Channel, Listener, Live, Timing, serve_runner};
use huxflux_protocol::{
    COMMAND_DONE, COMMAND_FAILED, Failure, Hello, HubMessage, LiveAnswer, LiveQuestion, PROTOCOL_VERSION,
    RunnerCommand, RunnerEvent, RunnerMessage,
};
use huxflux_store::Store;
use huxflux_web::Web;
use serde::{Serialize, de::DeserializeOwned};
use tokio::{sync::mpsc, time::timeout};

/// Does nothing by itself: a test decides how it answers.
pub struct Runner {
    machine: MachineId,
    spool: SpoolId,
    newest: u64,
    commands: VecDeque<RunnerCommand>,
    link: Link,
}

struct Link {
    sender: mpsc::Sender<RunnerMessage>,
    receiver: mpsc::Receiver<HubMessage>,
}

impl Link {
    fn open(store: Store, listener: Arc<dyn Listener>, live: Live, machine: MachineId) -> Self {
        let (sender, incoming) = mpsc::channel(64);
        let (outgoing, receiver) = mpsc::channel(64);
        let channel = Channel { incoming, outgoing };
        tokio::spawn(async move {
            serve_runner(Web::new(store), listener, &live, machine, channel, Timing::default()).await
        });
        Self { sender, receiver }
    }
}

impl Runner {
    pub(crate) async fn connect(hub: &crate::Hub, machine: MachineId) -> Self {
        let link = hub.link(machine);
        let mut runner =
            Self { machine, spool: SpoolId::generate(), newest: 0, commands: VecDeque::new(), link };
        runner.greet().await;
        runner
    }

    /// Drops the connection and opens a new one, as after a network failure.
    pub async fn reconnect(&mut self, hub: &crate::Hub) {
        self.link = hub.link(self.machine);
        self.commands.clear();
        self.greet().await;
    }

    async fn greet(&mut self) {
        let hello = Hello {
            protocol: PROTOCOL_VERSION,
            version: "test".into(),
            spool: self.spool,
            newest_event: self.newest,
            capabilities: vec![],
        };
        self.link.sender.send(RunnerMessage::Hello(hello)).await.unwrap();
        assert!(matches!(self.hear().await, HubMessage::Welcome { .. }));
    }

    async fn hear(&mut self) -> HubMessage {
        let message = timeout(Duration::from_secs(5), self.link.receiver.recv()).await;
        message.expect("the hub should say something").expect("the hub closed the connection")
    }

    /// Waits for the next question of the hub and answers it.
    pub async fn answer(&mut self, content: &impl Serialize) -> LiveQuestion {
        loop {
            let HubMessage::Ask(question) = self.hear().await else { continue };
            let data = serde_json::to_value(content).unwrap();
            let answer = LiveAnswer { id: question.id, data, failure: None };
            self.link.sender.send(RunnerMessage::Answer(answer)).await.unwrap();
            return question;
        }
    }

    /// The next command. Waits for as long as it takes.
    pub async fn next(&mut self) -> RunnerCommand {
        loop {
            if let Some(command) = self.commands.pop_front() {
                return command;
            }
            let heard = self.link.receiver.recv().await.expect("the hub closed the connection");
            if let HubMessage::Command(command) = heard {
                self.commands.push_back(command);
            }
        }
    }

    /// The next command, which must be of this kind.
    pub async fn expect<T: DeserializeOwned>(&mut self, kind: &str) -> (CommandId, T) {
        while self.commands.is_empty() {
            if let HubMessage::Command(command) = self.hear().await {
                self.commands.push_back(command);
            }
        }
        let command = self.commands.pop_front().unwrap();
        assert_eq!(command.kind, kind, "{}", command.data);
        (command.id, serde_json::from_value(command.data).unwrap())
    }

    /// Every command sent so far. Waits for one round trip so that none is still on its way.
    pub async fn pending(&mut self) -> Vec<RunnerCommand> {
        self.say("test.marker", &()).await;
        self.commands.drain(..).collect()
    }

    pub async fn done(&mut self, command: CommandId, content: &impl Serialize) {
        self.send(COMMAND_DONE, Some(command), content).await;
    }

    pub async fn fail(&mut self, command: CommandId, code: &str) {
        let failure = Failure { code: code.into(), message: "It did not work.".into() };
        self.send(COMMAND_FAILED, Some(command), &failure).await;
    }

    pub async fn say(&mut self, kind: &str, content: &impl Serialize) {
        self.send(kind, None, content).await;
    }

    /// Returns when the hub has saved everything the event caused.
    async fn send(&mut self, kind: &str, command: Option<CommandId>, content: &impl Serialize) {
        self.newest += 1;
        let data = serde_json::to_value(content).unwrap();
        let event = RunnerEvent { seq: self.newest, kind: kind.into(), command, data };
        self.link.sender.send(RunnerMessage::Event(event)).await.unwrap();
        loop {
            match self.hear().await {
                HubMessage::Ack { last_event } if last_event == self.newest => return,
                HubMessage::Command(command) => self.commands.push_back(command),
                _ => {}
            }
        }
    }
}

impl crate::Hub {
    /// A connection for a real runner. Dropping both ends cuts it.
    pub fn open(&self, machine: MachineId) -> (mpsc::Sender<RunnerMessage>, mpsc::Receiver<HubMessage>) {
        let link = self.link(machine);
        (link.sender, link.receiver)
    }

    fn link(&self, machine: MachineId) -> Link {
        Link::open(self.store.clone(), self.listener(), self.live.clone(), machine)
    }
}
