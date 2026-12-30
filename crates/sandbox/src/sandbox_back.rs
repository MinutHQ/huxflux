//! The way from outside to the programs in a restricted process, for a browser that looks at what an agent builds.

use std::{collections::BTreeSet, io, sync::Arc, time::Duration};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::{Mutex, mpsc},
    time::{Instant, timeout, timeout_at},
};

use crate::{
    sandbox_door::{Answers, Stream},
    sandbox_process::{PROXY_PORT, TOOLS_PORT},
};

const PATIENCE: Duration = Duration::from_secs(5);

/// Reaches the ports in one restricted process. A program there can take the place of `hux`, but then it only gets
/// connections that were meant for its own ports.
#[derive(Clone, Debug)]
pub struct Back(Arc<Mutex<mpsc::Receiver<Waiting>>>);

struct Waiting(Box<dyn Stream>);

impl std::fmt::Debug for Waiting {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Waiting")
    }
}

/// The end where connections from inside wait.
pub(crate) struct Entrance(mpsc::Sender<Waiting>);

impl Answers for Entrance {
    async fn answer(self: Arc<Self>, stream: Box<dyn Stream>) {
        self.0.send(Waiting(stream)).await.ok();
    }
}

pub(crate) fn way_back() -> (Entrance, Back) {
    let (waiting, back) = mpsc::channel(1);
    (Entrance(waiting), Back(Arc::new(Mutex::new(back))))
}

impl Back {
    /// `None` if no program listens on that port.
    pub async fn connect(&self, port: u16) -> io::Result<Option<Box<dyn Stream>>> {
        let end = Instant::now() + PATIENCE;
        loop {
            let next = async { self.0.lock().await.recv().await };
            let Waiting(mut stream) = timeout_at(end, next).await?.ok_or(io::ErrorKind::NotConnected)?;
            let mut answer = [0];
            let asked = async {
                stream.write_all(&port.to_be_bytes()).await?;
                stream.read_exact(&mut answer).await
            };
            // One that waited can have been closed since.
            if timeout_at(end, asked).await?.is_ok() {
                return Ok((answer == [1]).then_some(stream));
            }
        }
    }
}

/// Where a page finds `localhost`. It is never the restricted process of the browser itself.
#[derive(Clone, Debug, Default)]
pub enum Localhost {
    #[default]
    Closed,
    /// The programs of an agent with limits.
    Of(Back),
    /// This computer, for an agent without limits. Only these ports, because others belong to other programs.
    Here(BTreeSet<u16>),
}

impl Localhost {
    pub(crate) async fn connect(&self, port: u16) -> Result<Box<dyn Stream>, (&'static str, String)> {
        let refused = |why: &str| Err(("403 Forbidden", format!("localhost:{port} {why}")));
        let found = match self {
            Self::Closed => return refused("is not allowed."),
            // They lead out of there, with what the agent may use and a page may not.
            Self::Of(_) if [PROXY_PORT, TOOLS_PORT].contains(&port) => {
                return refused("belongs to Huxflux.");
            }
            Self::Of(back) => back.connect(port).await,
            Self::Here(ports) if !ports.contains(&port) => {
                return refused("isn't open for pages. The agent can open it with `allow`.");
            }
            Self::Here(_) => Ok(here(port).await),
        };
        let gone = |why| ("502 Bad Gateway", format!("localhost:{port} {why}"));
        found.map_err(|_| gone("can't be reached now."))?.ok_or_else(|| gone("has no program that answers."))
    }
}

async fn here(port: u16) -> Option<Box<dyn Stream>> {
    for address in ["127.0.0.1", "::1"] {
        if let Ok(Ok(stream)) = timeout(PATIENCE, TcpStream::connect((address, port))).await {
            return Some(Box::new(stream));
        }
    }
    None
}

/// Only by its name or number. Another name that leads here is refused like the rest of the user's network.
pub(crate) fn is_localhost(host: &str) -> bool {
    host == "localhost"
        || host.ends_with(".localhost")
        || host.parse::<std::net::IpAddr>().is_ok_and(|address| address.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_names_of_this_computer_are_meant() {
        for name in ["localhost", "app.localhost", "127.0.0.1", "127.9.9.9", "::1"] {
            assert!(is_localhost(name), "{name}");
        }
        for name in ["localhost.evil.dev", "notlocalhost", "0.0.0.0", "169.254.169.254", "10.0.0.1", ""] {
            assert!(!is_localhost(name), "{name}");
        }
    }

    #[tokio::test]
    async fn ports_that_lead_out_of_the_agents_process_are_closed() {
        let (_entrance, back) = way_back();
        for port in [PROXY_PORT, TOOLS_PORT] {
            let (status, why) = Localhost::Of(back.clone()).connect(port).await.err().unwrap();
            assert!(status.starts_with("403") && why.contains("Huxflux"), "{why}");
        }
        for closed in [Localhost::Closed, Localhost::Here([3000].into())] {
            assert!(closed.connect(4000).await.err().unwrap().0.starts_with("403"));
        }
    }
}
