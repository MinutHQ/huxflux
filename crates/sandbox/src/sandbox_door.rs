//! Where a restricted process reaches something outside. The other end belongs to one program and closes with it.

use std::{io, path::Path, sync::Arc, time::Duration};

use tempfile::TempPath;
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::{TcpListener, UnixListener},
    task::{JoinHandle, JoinSet},
    time::sleep,
};

/// Browsers and package managers open many at once. More than this wait.
const AT_ONCE: usize = 256;

/// A connection, whatever is below it.
pub trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

pub(crate) trait Answers: Send + Sync + 'static {
    fn answer(self: Arc<Self>, stream: Box<dyn Stream>) -> impl Future<Output = ()> + Send;
}

/// Closes when this is dropped, also what is open through it.
pub(crate) struct Door {
    server: JoinHandle<()>,
    pub(crate) at: Address,
}

pub(crate) enum Address {
    /// A socket in a folder that only this user can open.
    Socket(TempPath),
    /// A port of this computer, for systems where a process can't get a network of its own.
    Port(u16),
}

enum Listener {
    Socket(UnixListener),
    Port(TcpListener),
}

impl Listener {
    async fn accept(&self) -> io::Result<Box<dyn Stream>> {
        Ok(match self {
            Self::Socket(listener) => Box::new(listener.accept().await?.0),
            Self::Port(listener) => Box::new(listener.accept().await?.0),
        })
    }
}

impl Door {
    pub(crate) fn in_folder(sockets: &Path, inside: Arc<impl Answers>) -> io::Result<Self> {
        let file = tempfile::Builder::new().prefix("").make_in(sockets, |path| UnixListener::bind(path))?;
        let (listener, path) = file.into_parts();
        Ok(Self::open(Listener::Socket(listener), Address::Socket(path), inside))
    }

    /// With this name, also if one was there before.
    pub(crate) async fn named(path: &Path, inside: Arc<impl Answers>) -> io::Result<Self> {
        match tokio::fs::remove_file(path).await {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let listener = UnixListener::bind(path)?;
        Ok(Self::open(Listener::Socket(listener), Address::Socket(TempPath::try_from_path(path)?), inside))
    }

    pub(crate) async fn at_a_port(inside: Arc<impl Answers>) -> io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = listener.local_addr()?.port();
        Ok(Self::open(Listener::Port(listener), Address::Port(port), inside))
    }

    pub(crate) fn port(&self) -> Option<u16> {
        if let Address::Port(port) = self.at { Some(port) } else { None }
    }

    fn open(listener: Listener, at: Address, inside: Arc<impl Answers>) -> Self {
        Self { server: tokio::spawn(serve(listener, inside)), at }
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        self.server.abort();
    }
}

async fn serve(listener: Listener, inside: Arc<impl Answers>) {
    let mut open = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept(), if open.len() < AT_ONCE => match accepted {
                Ok(stream) => _ = open.spawn(Arc::clone(&inside).answer(stream)),
                // Such as too many open files, which can pass.
                Err(_) => sleep(Duration::from_millis(100)).await,
            },
            Some(_) = open.join_next() => {}
        }
    }
}
