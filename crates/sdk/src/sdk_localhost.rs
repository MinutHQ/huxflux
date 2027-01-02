//! Ports of a workspace at `localhost` of this device, over whichever way to the hub works.

use std::{io, sync::Arc};

use futures_util::{FutureExt, SinkExt, StreamExt};
use huxflux_tunnel::dial;
use huxflux_viewer::{self as viewer, Chosen, Local, LocalhostState, PART, Refusal, Told, Way, told};
use hyper::Method;
use serde_json::Value;
use tokio::io::AsyncReadExt;
use tokio_tungstenite::tungstenite::Message;

use crate::{
    sdk_hub::Hub,
    sdk_problem::{Failure, Problem, Result},
    sdk_ways::{Ask, Ways},
    sdk_work::{Threads, Work},
};

/// Ports of a workspace on this device until this is dropped, or the app ends.
pub struct Localhost {
    ports: Arc<viewer::Localhost>,
    work: Work,
    _threads: Arc<Threads>,
}

impl Hub {
    /// Lets `localhost` on this device lead to the ports of a workspace, at the same numbers. `state` says which are
    /// open. Only for an app that can listen, and only when the user asks for it.
    pub fn localhost(&self, workspace: &str, chosen: Chosen) -> Result<Localhost> {
        let workspace = workspace.parse().map_err(|error| Problem::new("invalid_id", format!("{error}")))?;
        let way = Arc::new(AnyWay(Arc::clone(&self.core.ways)));
        let work = self.sdk.work.clone();
        let ports = Arc::new(work.within(|| viewer::localhost(way, workspace, chosen)));
        Ok(Localhost { ports, work, _threads: Arc::clone(&self.threads) })
    }
}

impl Localhost {
    pub fn state(&self) -> LocalhostState {
        self.ports.state()
    }

    /// Waits until the state is another one than `known`. Fails with `localhost_off` once nothing can change any more.
    pub async fn next(&self, known: LocalhostState) -> Result<LocalhostState> {
        let ports = Arc::clone(&self.ports);
        self.work.run(async move { Ok(ports.next(&known).await?) }).await
    }

    /// Replaces what was chosen. Connections to ports that aren't chosen any more end.
    pub async fn choose(&self, chosen: Chosen) -> Result<()> {
        let ports = Arc::clone(&self.ports);
        self.work.run(async move { Ok(ports.choose(chosen).await?) }).await
    }

    /// Puts a port of the workspace at the port `at` of this device, or tries the same one again.
    pub async fn put(&self, port: u16, at: u16) -> Result<()> {
        let ports = Arc::clone(&self.ports);
        self.work.run(async move { Ok(ports.put(port, at).await?) }).await
    }
}

struct AnyWay(Arc<Ways>);

#[async_trait::async_trait]
impl Way for AnyWay {
    async fn follow(&self, content: Value) -> Result<Told, Refusal> {
        let refusal = |failure: Failure| {
            let can_pass = failure.can_pass();
            let Problem { code, message } = failure.into();
            let is_final = !can_pass && code != "workspace_not_ready";
            Refusal { code, message, is_final }
        };
        let way = self.0.way_now().await.map_err(refusal)?;
        let answer = self.0.start_over(way, Ask::json(Method::POST, "/v1/localhost", &content)).await;
        let ways = Arc::clone(&self.0);
        // The hub ends it with this answer, so everything has to begin again on the new way.
        Ok(told(answer.map_err(refusal)?)
            .await?
            .take_until(async move { ways.left(way).await }.boxed())
            .boxed())
    }

    async fn pass(&self, path: &str, local: Local) -> io::Result<()> {
        let way = self.0.way_now().await.map_err(|failure| io::Error::other(Problem::from(failure)))?;
        if way.through_relay {
            let distant = self.0.distant().await.ok_or(io::ErrorKind::NotConnected)?;
            return distant.pass(path, local).await;
        }
        let (http, url, token) = self.0.at_home().ok_or(io::ErrorKind::NotConnected)?;
        let address = format!("{url}{path}").parse().map_err(io::Error::other)?;
        let socket = dial(&http, address, Some(token.reveal())).await;
        pass(socket.map_err(|error| io::Error::other(error.to_string()))?, local).await
    }
}

/// Each side says with an empty message that it has said everything. Without that, it broke off.
async fn pass(socket: huxflux_tunnel::Socket, Local { mut from, mut to }: Local) -> io::Result<()> {
    let (mut sink, mut stream) = socket.split();
    let sends = async {
        loop {
            let mut part = Vec::with_capacity(PART);
            let length = from.read_buf(&mut part).await?;
            sink.send(Message::Binary(part.into())).await.map_err(io::Error::other)?;
            if length == 0 {
                return std::future::pending::<io::Result<()>>().await;
            }
        }
    };
    let takes = async {
        while let Some(message) = stream.next().await {
            match message.map_err(io::Error::other)? {
                Message::Binary(part) if part.is_empty() => return Ok(()),
                Message::Binary(part) => to.write(&part).await?,
                Message::Close(_) => break,
                _ => {}
            }
        }
        Err(io::ErrorKind::ConnectionReset.into())
    };
    tokio::select! {
        ended = sends => ended,
        ended = takes => ended,
    }?;
    to.finish().await
}
