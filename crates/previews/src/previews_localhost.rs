//! Which devices have the ports of a workspace now. Nothing of it is saved.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use huxflux_kernel::{Error, ErrorKind, LocalhostId, MachineId, Result, WorkspaceId};
use huxflux_protocol::{ConnectServer, FindServer, FoundServer};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio_util::sync::CancellationToken;

use crate::{
    previews_localhost_model::{Localhost, OffReason},
    previews_servers::{Servers, Stream},
};

const MOST: usize = 32;
/// Of one workspace on one device. All of them fit into the connection of an app.
const CONNECTIONS: usize = 100;
const NOBODY: &str = "server_not_found";

#[derive(Default)]
pub(crate) struct Localhosts(Mutex<BTreeMap<LocalhostId, Arc<Shared>>>);

pub(crate) struct Shared {
    pub(crate) localhost: Localhost,
    pub(crate) end: CancellationToken,
    reason: Mutex<Option<OffReason>>,
    room: Arc<Semaphore>,
    /// Who answered at a port last. It is checked again for each connection.
    starters: Mutex<HashMap<u16, String>>,
}

impl Localhosts {
    /// Ends what the same app had before for the same workspace, which it may have lost.
    pub(crate) fn add(&self, localhost: Localhost, end: CancellationToken) -> Result<Arc<Shared>> {
        let mut all = self.lock();
        let what = |one: &Localhost| (one.client.clone(), one.workspace);
        let is_older = |one: &&Arc<Shared>| what(&one.localhost) == what(&localhost);
        let older: Vec<_> = all.values().filter(is_older).map(|one| one.localhost.id).collect();
        if all.len() - older.len() >= MOST {
            let text = "Too many workspaces are used as localhost. End one first.";
            return Err(Error::new(ErrorKind::Limited, "too_many_localhosts", text));
        }
        for id in &older {
            if let Some(shared) = all.remove(id) {
                shared.off(OffReason::Replaced);
            }
        }
        let shared = Arc::new(Shared {
            localhost,
            end,
            reason: Mutex::default(),
            room: Arc::new(Semaphore::new(CONNECTIONS)),
            starters: Mutex::default(),
        });
        all.insert(shared.localhost.id, Arc::clone(&shared));
        Ok(shared)
    }

    pub(crate) fn list(&self) -> Vec<Localhost> {
        self.lock().values().map(|shared| shared.localhost.clone()).collect()
    }

    /// Nobody but the app that turned it on gets a connection.
    pub(crate) fn of(&self, client: &str, id: LocalhostId) -> Result<Arc<Shared>> {
        let shared = self.lock().get(&id).cloned();
        shared.filter(|shared| shared.localhost.client == client).ok_or_else(missing)
    }

    /// Without a reason, the device is only gone. `false` if it isn't there.
    pub(crate) fn close(&self, id: LocalhostId, reason: Option<OffReason>) -> bool {
        let closed = self.lock().remove(&id);
        closed.inspect(|shared| reason.into_iter().for_each(|reason| shared.off(reason))).is_some()
    }

    /// What each needs to stay: its workspace and its app.
    pub(crate) fn needs(&self) -> Vec<(LocalhostId, WorkspaceId, Option<String>)> {
        let needs = |one: Localhost| (one.id, one.workspace, Some(one.client));
        self.list().into_iter().map(needs).collect()
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<LocalhostId, Arc<Shared>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Shared {
    fn off(&self, reason: OffReason) {
        self.reason.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert(reason);
        self.end.cancel();
    }

    /// `None` if only the hub stops, or nothing has ended.
    pub(crate) fn reason(&self) -> Option<OffReason> {
        *self.reason.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn place(&self) -> Result<OwnedSemaphorePermit> {
        Arc::clone(&self.room).try_acquire_owned().map_err(|_| {
            let text = "This workspace has too many connections from that device.";
            Error::new(ErrorKind::Limited, "too_many_connections", text)
        })
    }

    /// Only to a program that was started in this workspace. The machine proves that for each connection.
    pub(crate) async fn connect(&self, servers: &dyn Servers, port: u16) -> Result<Box<dyn Stream>> {
        let known = self.starters().get(&port).cloned();
        if let Some(starter) = known {
            match self.connect_to(servers, port, starter).await {
                Err(error) if error.code() == NOBODY => {}
                done => return done,
            }
        }
        let (machine, workspace) = (self.localhost.machine, self.localhost.workspace);
        for process in servers.list(machine, workspace).await? {
            if !process.ports.iter().any(|open| open.port == port) {
                continue;
            }
            let wanted = FindServer { workspace, process: process.id, port };
            let connected = match servers.find(machine, wanted).await {
                Ok(FoundServer { starter, .. }) => self.connect_to(servers, port, starter).await,
                Err(error) => Err(error),
            };
            match connected {
                Err(error) if error.code() == NOBODY => {}
                done => return done,
            }
        }
        self.starters().remove(&port);
        Err(Error::not_found(NOBODY, format!("Nothing in this workspace listens on port {port} now.")))
    }

    async fn connect_to(&self, servers: &dyn Servers, port: u16, starter: String) -> Result<Box<dyn Stream>> {
        let Localhost { machine, workspace, .. } = self.localhost;
        let wanted = ConnectServer { workspace, starter, port };
        let stream = servers.connect(machine, &wanted).await?;
        self.starters().insert(port, wanted.starter);
        Ok(stream)
    }

    fn starters(&self) -> MutexGuard<'_, HashMap<u16, String>> {
        self.starters.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(crate) fn new_localhost(
    workspace: WorkspaceId,
    machine: MachineId,
    client: String,
    opened_at_ms: i64,
) -> Localhost {
    Localhost { id: LocalhostId::generate(), workspace, machine, client, opened_at_ms }
}

pub(crate) fn missing() -> Error {
    Error::not_found("localhost_not_found", "This workspace isn't used as localhost by this app now.")
}

#[cfg(test)]
mod tests {
    use std::io;

    use huxflux_protocol::{RunningProcess, ShownPlace};
    use tokio::io::duplex;

    use super::*;
    use crate::previews_localhost_model::tests::process;

    /// Each process is its own starter, and the last one in the list answers at its ports.
    #[derive(Default)]
    struct Machine {
        runs: Mutex<Vec<RunningProcess>>,
        connected: Mutex<Vec<String>>,
    }

    impl Machine {
        fn run(&self, processes: Vec<RunningProcess>) {
            *self.runs.lock().unwrap() = processes;
        }

        fn answers(&self, name: &str, port: u16) -> Result<()> {
            let runs = self.runs.lock().unwrap();
            let last = runs.iter().rfind(|one| one.ports.iter().any(|open| open.port == port));
            if last.is_some_and(|one| one.id == name) { Ok(()) } else { Err(Error::not_found(NOBODY, "")) }
        }
    }

    #[async_trait::async_trait]
    impl Servers for Machine {
        async fn find(&self, _: MachineId, wanted: FindServer) -> Result<FoundServer> {
            self.answers(&wanted.process, wanted.port)?;
            Ok(FoundServer { starter: wanted.process, name: String::new() })
        }

        async fn connect(&self, _: MachineId, wanted: &ConnectServer) -> Result<Box<dyn Stream>> {
            self.answers(&wanted.starter, wanted.port)?;
            self.connected.lock().unwrap().push(wanted.starter.clone());
            Ok(Box::new(duplex(1).0))
        }

        async fn list(&self, _: MachineId, _: WorkspaceId) -> Result<Vec<RunningProcess>> {
            Ok(self.runs.lock().unwrap().clone())
        }

        async fn show_place(&self, _: MachineId) -> Result<ShownPlace> {
            Err(Error::internal(io::Error::other("not here")))
        }
    }

    fn add(all: &Localhosts, client: &str, workspace: WorkspaceId) -> Result<Arc<Shared>> {
        let new = new_localhost(workspace, MachineId::generate(), client.into(), 0);
        all.add(new, CancellationToken::new())
    }

    #[test]
    fn an_app_has_a_workspace_once_and_for_itself() {
        let (all, here) = (Localhosts::default(), WorkspaceId::generate());
        let first = add(&all, "phone", here).unwrap();
        let other = add(&all, "laptop", here).unwrap();
        let elsewhere = add(&all, "phone", WorkspaceId::generate()).unwrap();
        let second = add(&all, "phone", here).unwrap();
        assert_eq!((first.end.is_cancelled(), first.reason()), (true, Some(OffReason::Replaced)));
        assert!([&other, &elsewhere, &second].iter().all(|one| !one.end.is_cancelled()));
        let id = second.localhost.id;
        assert!(all.of("phone", id).is_ok());
        for (client, id) in [("laptop", id), ("phone", first.localhost.id)] {
            assert_eq!(all.of(client, id).err().unwrap().code(), "localhost_not_found");
        }
        assert!(all.close(id, Some(OffReason::Closed)) && !all.close(id, None));
        assert_eq!((second.end.is_cancelled(), second.reason()), (true, Some(OffReason::Closed)));
        assert_eq!(all.list().len(), 2);
    }

    #[test]
    fn there_are_not_more_than_the_hub_can_look_after() {
        let all = Localhosts::default();
        let here = WorkspaceId::generate();
        add(&all, "phone", here).unwrap();
        for _ in 1..MOST {
            add(&all, "phone", WorkspaceId::generate()).unwrap();
        }
        assert_eq!(add(&all, "laptop", here).err().unwrap().code(), "too_many_localhosts");
        add(&all, "phone", here).unwrap();
        let one = add(&Localhosts::default(), "phone", here).unwrap();
        let places: Vec<_> = (0..CONNECTIONS).map(|_| one.place().unwrap()).collect();
        assert_eq!(one.place().unwrap_err().code(), "too_many_connections");
        drop(places);
        assert!(one.place().is_ok());
    }

    #[tokio::test]
    async fn a_connection_goes_to_whoever_listens_in_the_workspace_now() {
        let (machine, here) = (Machine::default(), WorkspaceId::generate());
        let shared = add(&Localhosts::default(), "phone", here).unwrap();
        let connect = async |port| shared.connect(&machine, port).await.map(drop).map_err(|e| e.code());
        assert_eq!(connect(3000).await, Err(NOBODY));
        machine.run(vec![process("old", here, &[3000])]);
        connect(3000).await.unwrap();
        assert_eq!(connect(3001).await, Err(NOBODY));
        // The agent starts another one at the same port.
        machine.run(vec![process("new", here, &[3000, 3001])]);
        connect(3000).await.unwrap();
        connect(3001).await.unwrap();
        // The one that is listed first doesn't have to be the one that answers.
        machine.run(vec![process("first", here, &[3000]), process("second", here, &[3000])]);
        connect(3000).await.unwrap();
        machine.run(vec![]);
        assert_eq!(connect(3000).await, Err(NOBODY));
        assert_eq!(*machine.connected.lock().unwrap(), ["old", "new", "new", "second"]);
    }
}
