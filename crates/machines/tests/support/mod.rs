use std::{path::Path, sync::Arc, time::Duration};

use huxflux_access::{Device, create_pairing_code};
use huxflux_kernel::{Error, MachineId, Result, SpoolId, Supervisor};
use huxflux_machines::{
    Channel, Ended, Listener, Live, MIGRATIONS, Machine, Timing, machines, pair_machine, serve_runner,
};
use huxflux_policy::Caller;
use huxflux_protocol::{Hello, HubMessage, PROTOCOL_VERSION, RunnerEvent, RunnerMessage};
use huxflux_store::{Clock, Migration, Replay, Store, Tx};
use huxflux_web::Web;
use tempfile::TempDir;
use tokio::{sync::mpsc, task::JoinHandle, time::timeout};
use tokio_util::sync::CancellationToken;

const SEEN: Migration =
    Migration { feature: "test", version: 1, sql: "CREATE TABLE test_seen (seq INTEGER, kind TEXT) STRICT;" };

/// Saves each event in the hub's own transaction, as the agents feature will.
pub(crate) struct Recorder;

impl Listener for Recorder {
    fn received(&self, tx: &mut Tx<'_>, _: MachineId, event: &RunnerEvent) -> Result<()> {
        tx.connection().execute("INSERT INTO test_seen VALUES (?1, ?2)", (event.seq, &event.kind))?;
        match event.kind.as_str() {
            "unacceptable" => Err(Error::conflict("unknown_agent", "")),
            "database broken" => Err(Error::internal(std::io::Error::other("disk"))),
            _ => Ok(()),
        }
    }
}

pub(crate) struct Hub {
    pub(crate) store: Store,
    pub(crate) live: Live,
    pub(crate) stop: CancellationToken,
    pub(crate) timing: Timing,
    directory: Option<TempDir>,
}

pub(crate) fn hub() -> Hub {
    let directory = TempDir::new().unwrap();
    let mut hub = hub_in(directory.path());
    hub.directory = Some(directory);
    hub
}

pub(crate) fn hub_in(directory: &Path) -> Hub {
    let migrations = [huxflux_access::MIGRATIONS, MIGRATIONS, &[SEEN]].concat();
    let path = directory.join("hub.db");
    let (store, service) = if path.exists() {
        Store::open(&path, &migrations).unwrap()
    } else {
        huxflux_testkit::new_store(&path, &migrations, Clock::default())
    };
    let stop = CancellationToken::new();
    let stopped = stop.clone().cancelled_owned();
    tokio::spawn(Supervisor::new(Duration::from_secs(5)).with(service).run(stopped));
    Hub { store, live: Live::default(), stop, timing: Timing::default(), directory: None }
}

impl Hub {
    pub(crate) async fn write<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Tx<'_>) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        self.store.write(work).await
    }

    pub(crate) async fn pair(&self, name: &'static str) -> (MachineId, String) {
        let code =
            self.write(|tx| create_pairing_code(tx, Caller::User, Device::Machine)).await.unwrap().code;
        self.write(move |tx| pair_machine(tx, &code, name)).await.unwrap()
    }

    pub(crate) async fn machine(&self) -> Machine {
        self.store.read(machines).await.unwrap().pop().unwrap()
    }

    pub(crate) async fn seen(&self) -> Vec<u64> {
        self.rows("SELECT seq FROM test_seen ORDER BY rowid").await
    }

    pub(crate) async fn rows<T: rusqlite::types::FromSql + Send + 'static>(
        &self,
        sql: &'static str,
    ) -> Vec<T> {
        let read = self.store.read(move |connection| {
            let mut statement = connection.prepare(sql)?;
            let rows = statement.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        });
        read.await.unwrap()
    }

    pub(crate) async fn event_kinds(&self) -> Vec<String> {
        match self.store.events_after(0, 1000).await.unwrap() {
            Replay::Events(events) => events.into_iter().map(|event| event.kind).collect(),
            Replay::Reset => panic!("unexpected reset"),
        }
    }

    pub(crate) fn open(&self, machine: MachineId) -> Link {
        let (sender, incoming) = mpsc::channel(64);
        let (outgoing, receiver) = mpsc::channel(64);
        let web = Web { stop: self.stop.clone(), ..Web::new(self.store.clone()) };
        let (live, timing) = (self.live.clone(), self.timing);
        let channel = Channel { incoming, outgoing };
        let served = tokio::spawn(async move {
            serve_runner(web, Arc::new(Recorder), &live, machine, channel, timing).await
        });
        Link { sender, receiver, served }
    }

    pub(crate) async fn connect(&self, machine: MachineId, spool: SpoolId, newest_event: u64) -> (Link, u64) {
        let mut link = self.open(machine);
        link.say(RunnerMessage::Hello(hello(spool, newest_event))).await;
        let HubMessage::Welcome { last_event } = link.hear().await else { panic!("not welcome") };
        (link, last_event)
    }
}

/// The runner's end of a connection.
pub(crate) struct Link {
    pub(crate) sender: mpsc::Sender<RunnerMessage>,
    pub(crate) receiver: mpsc::Receiver<HubMessage>,
    pub(crate) served: JoinHandle<Result<Ended>>,
}

impl Link {
    pub(crate) async fn say(&self, message: RunnerMessage) {
        self.sender.send(message).await.unwrap();
    }

    /// The next message that isn't a ping.
    pub(crate) async fn hear(&mut self) -> HubMessage {
        loop {
            let message = timeout(Duration::from_secs(5), self.receiver.recv()).await;
            match message.expect("the hub should say something").expect("the hub closed the connection") {
                HubMessage::Ping => {}
                message => return message,
            }
        }
    }

    pub(crate) async fn ended(self) -> Result<Ended> {
        timeout(Duration::from_secs(5), self.served).await.expect("the connection should end").unwrap()
    }
}

pub(crate) fn hello(spool: SpoolId, newest_event: u64) -> Hello {
    Hello {
        protocol: PROTOCOL_VERSION,
        version: "1.2.3".into(),
        spool,
        newest_event,
        capabilities: vec![],
        computer: Some("salt:hash".into()),
    }
}

pub(crate) fn event(seq: u64, kind: &str) -> RunnerMessage {
    RunnerMessage::Event(RunnerEvent { seq, kind: kind.into(), command: None, data: serde_json::json!({}) })
}
