use std::{
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::watch,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Network {
    Fine,
    /// Nothing can connect.
    Away,
    /// Connections stay, but nothing arrives any more.
    Silent,
}

/// The network between an app and its hub.
pub(crate) struct Gate {
    pub(crate) address: SocketAddr,
    network: watch::Sender<Network>,
    /// Each new one ends all connections.
    cuts: watch::Sender<u32>,
    /// How many bytes of the hub still arrive, before the connection is cut.
    left: Arc<AtomicUsize>,
}

impl Gate {
    pub(crate) async fn to(hub: SocketAddr) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (network, cuts) = (watch::Sender::new(Network::Fine), watch::Sender::new(0));
        let left = Arc::new(AtomicUsize::new(usize::MAX));
        let (states, ends, counted) = (network.clone(), cuts.clone(), Arc::clone(&left));
        tokio::spawn(async move {
            while let Ok((near, _)) = listener.accept().await {
                if *states.borrow() == Network::Away {
                    continue;
                }
                let (states, mut end, counted) = (states.clone(), ends.subscribe(), Arc::clone(&counted));
                tokio::spawn(async move {
                    let far = TcpStream::connect(hub).await.unwrap();
                    tokio::select! {
                        () = carry(near, far, states, &counted) => {}
                        _ = end.changed() => {}
                    }
                });
            }
        });
        Self { address, network, cuts, left }
    }

    pub(crate) fn url(&self) -> String {
        format!("http://{}", self.address)
    }

    pub(crate) fn cut(&self) {
        self.cuts.send_modify(|cuts| *cuts += 1);
    }

    /// Cuts in the middle of something, once.
    pub(crate) fn cut_after(&self, bytes: usize) {
        self.left.store(bytes, Ordering::SeqCst);
    }

    pub(crate) fn becomes(&self, network: Network) {
        self.network.send_replace(network);
        if network == Network::Away {
            self.cut();
        }
    }
}

async fn carry(near: TcpStream, far: TcpStream, network: watch::Sender<Network>, left: &AtomicUsize) {
    let ((mut near_in, mut near_out), (mut far_in, mut far_out)) = (near.into_split(), far.into_split());
    let up = async {
        let mut bytes = vec![0; 16 * 1024];
        while let Ok(count @ 1..) = near_in.read(&mut bytes).await {
            network.subscribe().wait_for(|network| *network != Network::Silent).await.unwrap();
            if far_out.write_all(&bytes[..count]).await.is_err() {
                return;
            }
        }
    };
    let down = async {
        let mut bytes = vec![0; 16 * 1024];
        while let Ok(count @ 1..) = far_in.read(&mut bytes).await {
            network.subscribe().wait_for(|network| *network != Network::Silent).await.unwrap();
            let before = left.load(Ordering::SeqCst);
            let allowed = count.min(before);
            if near_out.write_all(&bytes[..allowed]).await.is_err() {
                return;
            }
            if before != usize::MAX {
                left.store(if allowed < count { usize::MAX } else { before - allowed }, Ordering::SeqCst);
            }
            if allowed < count {
                return;
            }
        }
    };
    tokio::select! {
        () = up => {}
        () = down => {}
    }
}
