use std::time::Duration;

use anyhow::{Context, ensure};
use futures_util::{SinkExt, StreamExt};
use huxflux_kernel::{Retry, Service, Token};
use huxflux_protocol::{HubMessage, RunnerMessage};
use huxflux_runner::{Channel, Ended, Runner, Timing};
use reqwest::{
    Method, StatusCode, Upgraded,
    header::{CONNECTION, SEC_WEBSOCKET_ACCEPT, SEC_WEBSOCKET_KEY, SEC_WEBSOCKET_VERSION, UPGRADE},
};
use tokio::{
    sync::{mpsc, watch},
    time::{Instant, sleep, timeout},
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message,
        handshake::{client::generate_key, derive_accept_key},
        protocol::Role,
    },
};
use tokio_util::sync::CancellationToken;

use crate::{
    cli_api::{HubApi, explain},
    cli_pairing::{Pairing, RunnerArguments},
    cli_settings::Settings,
};

const PATIENCE: Duration = Duration::from_secs(10);
/// Messages that wait between the network and the runner, in each direction.
const QUEUE: usize = 256;

type Socket = WebSocketStream<Upgraded>;

/// Keeps the runner connected to its hub.
pub(crate) struct Link {
    api: HubApi,
    pairing: Pairing,
}

pub(crate) struct LinkService {
    link: Link,
    runner: Runner,
}

enum Opened {
    Yes(Box<Socket>),
    /// The hub doesn't know this machine.
    Unknown(String),
}

impl Link {
    pub(crate) async fn prepare(
        settings: &Settings,
        RunnerArguments { code, name, token_file, code_file }: RunnerArguments,
    ) -> anyhow::Result<Self> {
        let pairing = match token_file {
            Some(file) => Pairing::given(settings, file).await?,
            None => Pairing::prepare(settings, code, code_file, name).await?,
        };
        Ok(Self { api: HubApi::new(settings.hub_address().clone())?, pairing })
    }

    /// This machine's token, also after it was paired again.
    pub(crate) fn token(&self) -> watch::Receiver<Token> {
        self.pairing.followed_token()
    }

    pub(crate) fn with(self, runner: Runner) -> LinkService {
        LinkService { link: self, runner }
    }

    async fn open(&self) -> anyhow::Result<Opened> {
        let key = generate_key();
        let request = self
            .api
            .request(Method::GET, "v1/runner")
            .bearer_auth(self.pairing.token())
            .header(CONNECTION, "Upgrade")
            .header(UPGRADE, "websocket")
            .header(SEC_WEBSOCKET_VERSION, "13")
            .header(SEC_WEBSOCKET_KEY, &key);
        let response = timeout(PATIENCE, request.send()).await.context("the hub doesn't answer")??;
        if response.status() == StatusCode::UNAUTHORIZED {
            return Ok(Opened::Unknown(explain(response).await));
        }
        if response.status() != StatusCode::SWITCHING_PROTOCOLS {
            anyhow::bail!(explain(response).await);
        }
        let accepted = response.headers().get(SEC_WEBSOCKET_ACCEPT).map(|value| value.as_bytes().to_vec());
        ensure!(accepted == Some(derive_accept_key(key.as_bytes()).into()), "this is not a hub");
        let upgraded = response.upgrade().await?;
        Ok(Opened::Yes(Box::new(WebSocketStream::from_raw_socket(upgraded, Role::Client, None).await)))
    }
}

#[async_trait::async_trait]
impl Service for LinkService {
    fn name(&self) -> &'static str {
        "link"
    }

    async fn run(mut self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        tokio::select! { () = stop.cancelled() => Ok(()), result = self.keep_connected() => result }
    }
}

impl LinkService {
    /// Never gives up, because the agents on this machine go on without the hub.
    async fn keep_connected(&mut self) -> anyhow::Result<()> {
        let mut retry = Retry::default();
        loop {
            let started = Instant::now();
            let wait = match self.link.open().await {
                Ok(Opened::Yes(socket)) => {
                    tracing::info!("connected to the hub");
                    // An error here comes from this machine's own buffer, and can't be repaired by trying again.
                    match self.serve(*socket).await? {
                        Ended::Refused { message, .. } => {
                            tracing::error!("the hub refused this machine: {message}");
                            retry.much_later()
                        }
                        ended => {
                            tracing::warn!(?ended, "lost the hub; agents continue");
                            retry.after(started.elapsed())
                        }
                    }
                }
                Ok(Opened::Unknown(message)) => match self.link.pairing.renew().await {
                    Ok(()) => {
                        tracing::info!("paired with the hub on this computer again");
                        retry.after(Duration::ZERO)
                    }
                    Err(error) => {
                        tracing::error!("{message} {error:#}");
                        retry.much_later()
                    }
                },
                Err(error) => {
                    tracing::debug!("no connection to the hub: {error:#}");
                    retry.after(Duration::ZERO)
                }
            };
            sleep(wait).await;
        }
    }

    async fn serve(&self, socket: Socket) -> anyhow::Result<Ended> {
        let (sender, incoming) = mpsc::channel(QUEUE);
        let (outgoing, receiver) = mpsc::channel(QUEUE);
        let served = self.runner.serve(Channel { incoming, outgoing }, Timing::default());
        tokio::join!(served, carry(socket, sender, receiver)).0.map_err(|error| anyhow::anyhow!("{error}"))
    }
}

/// Ends when either side does.
async fn carry(
    socket: Socket,
    incoming: mpsc::Sender<HubMessage>,
    mut outgoing: mpsc::Receiver<RunnerMessage>,
) {
    let (mut sink, mut stream) = socket.split();
    let receive = async {
        while let Some(Ok(message)) = stream.next().await {
            let Message::Text(text) = message else { continue };
            let sent = match serde_json::from_str(&text) {
                Ok(message) => incoming.send(message).await.is_ok(),
                Err(error) => {
                    tracing::error!("the hub sent something unknown: {error}");
                    false
                }
            };
            if !sent {
                return;
            }
        }
    };
    let send = async {
        let mut messages = Vec::with_capacity(QUEUE);
        while outgoing.recv_many(&mut messages, QUEUE).await > 0 {
            for message in messages.drain(..) {
                // Can't fail: these messages have no maps with keys that aren't text.
                let text = serde_json::to_string(&message).unwrap_or_default();
                if sink.feed(Message::text(text)).await.is_err() {
                    return;
                }
            }
            // Together, because each write to the network costs more than most messages.
            if sink.flush().await.is_err() {
                return;
            }
        }
        sink.close().await.ok();
    };
    tokio::select! { () = receive => {}, () = send => {} }
}
