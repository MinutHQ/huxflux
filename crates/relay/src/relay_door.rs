//! Where strangers come to the web addresses of hubs. The encryption ends at the hub, so nothing here can read it.

use std::{net::SocketAddr, sync::Arc, time::Duration};

use tokio::{
    io::{AsyncWriteExt, copy_bidirectional},
    net::{TcpListener, TcpStream},
    select,
    sync::Semaphore,
    task::JoinSet,
    time::{sleep, timeout},
};
use tokio_util::sync::CancellationToken;

use crate::{
    relay_guests::Guest,
    relay_hello::{Hello, read_hello},
    relay_http::{PATIENCE, signed_out},
    relay_hubs::{Relay, Waiting},
    relay_pipe::pipe_bytes,
    relay_visitors::Visitors,
};

/// Of connections that haven't said yet where they want to go.
const UNFINISHED: usize = 1_000;
const UNFINISHED_EACH_ADDRESS: usize = 50;
/// Of strangers at all hubs together.
const STRANGERS: usize = 5_000;
const A_MINUTE_EACH_ADDRESS: usize = 300;
/// Of connections for other names. What answers there sees only the address of the relay.
const OTHERS_EACH_ADDRESS: usize = 1_000;

/// The answers of TLS to a name that isn't there, and to a hub that can't take more.
const UNKNOWN_NAME: [u8; 7] = [21, 3, 3, 0, 2, 2, 112];
const NO_ROOM: [u8; 7] = [21, 3, 3, 0, 2, 2, 80];

/// Who may come in to hubs, and what happens to the others.
#[derive(Clone, Debug)]
pub struct Door {
    /// Connections to hubs of each network address at once.
    pub each_address: usize,
    /// Where connections go that are for none of our names, unchanged. `None` ends them.
    pub others: Option<String>,
}

impl Default for Door {
    fn default() -> Self {
        Self { each_address: 100, others: None }
    }
}

struct Entry {
    relay: Relay,
    others: Option<String>,
    arriving: Visitors,
    visitors: Visitors,
    passing: Visitors,
    room: Arc<Semaphore>,
}

/// Returns once the relay stops. `listener` must get the connections as clients open them, without anything in between
/// that ends the encryption or hides their addresses.
pub async fn serve_strangers(listener: TcpListener, relay: Relay, door: Door) {
    let stop = relay.stopped();
    let entry = Arc::new(Entry {
        relay,
        others: door.others,
        arriving: Visitors::new(UNFINISHED_EACH_ADDRESS, usize::MAX),
        visitors: Visitors::new(door.each_address, A_MINUTE_EACH_ADDRESS),
        passing: Visitors::new(OTHERS_EACH_ADDRESS, usize::MAX),
        room: Arc::new(Semaphore::new(STRANGERS)),
    });
    let unfinished = Arc::new(Semaphore::new(UNFINISHED));
    let mut connections = JoinSet::new();
    loop {
        let (io, from) = select! {
            () = stop.cancelled() => return,
            Some(_) = connections.join_next() => continue,
            accepted = listener.accept() => match accepted {
                Ok(accepted) => accepted,
                Err(error) => {
                    // Too many open files, for example. Trying again at once would only keep the computer busy.
                    tracing::warn!("a connection could not be accepted: {error}");
                    sleep(Duration::from_millis(100)).await;
                    continue;
                }
            },
        };
        let Ok(place) = Arc::clone(&unfinished).try_acquire_owned() else { continue };
        let Some(arriving) = entry.arriving.enter(from.ip()) else { continue };
        let entry = Arc::clone(&entry);
        connections.spawn(async move {
            let mut io = io;
            io.set_nodelay(true).ok();
            let hello = read_hello(&mut io).await;
            drop((place, arriving));
            if let Some(hello) = hello {
                entry.let_in(io, from, hello).await;
            }
        });
    }
}

impl Entry {
    async fn let_in(&self, io: TcpStream, from: SocketAddr, hello: Hello) {
        let Some(name) = &hello.name else { return refuse(io, UNKNOWN_NAME).await };
        let Some(hub) = self.relay.names().and_then(|names| names.find(name)) else {
            let Some(_passing) = self.passing.enter(from.ip()) else { return refuse(io, NO_ROOM).await };
            return self.pass_to_others(io, &hello.bytes).await;
        };
        let Some(_visit) = self.visitors.enter(from.ip()) else { return refuse(io, NO_ROOM).await };
        let Ok(_room) = self.room.try_acquire() else { return refuse(io, NO_ROOM).await };
        match self.relay.wait_as_stranger(&hub) {
            // The same for a hub that is away, so that nobody learns which names exist.
            None => refuse(io, UNKNOWN_NAME).await,
            Some(Err(_)) => refuse(io, NO_ROOM).await,
            Some(Ok((waiting, open))) => join(io, hello.bytes, waiting, open).await,
        }
    }

    async fn pass_to_others(&self, mut io: TcpStream, first: &[u8]) {
        let Some(others) = &self.others else { return refuse(io, UNKNOWN_NAME).await };
        let Ok(Ok(mut other)) = timeout(PATIENCE, TcpStream::connect(others)).await else {
            tracing::warn!("nothing answers at {others}");
            return;
        };
        other.set_nodelay(true).ok();
        if other.write_all(first).await.is_ok() {
            copy_bidirectional(&mut io, &mut other).await.ok();
        }
    }
}

async fn join(io: TcpStream, first: Vec<u8>, mut waiting: Waiting, open: CancellationToken) {
    let hub: Option<Guest> = waiting.hub.clone();
    let passing = async {
        match timeout(PATIENCE, &mut waiting.other).await {
            Ok(Ok(other)) => pipe_bytes(first, io, other).await,
            _ => refuse(io, UNKNOWN_NAME).await,
        }
    };
    select! {
        () = signed_out(hub.as_ref()) => {}
        () = open.cancelled() => {}
        () = passing => {}
    }
}

async fn refuse(mut io: TcpStream, answer: [u8; 7]) {
    timeout(PATIENCE, io.write_all(&answer)).await.ok();
    io.shutdown().await.ok();
}
