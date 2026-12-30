//! Carries bytes over a WebSocket, because every host and every network lets those through.

use std::{io, time::Duration};

use futures_util::{SinkExt, StreamExt, future::ready};
use huxflux_kernel::{Error, Result};
use reqwest::{
    Client, StatusCode, Upgraded,
    header::{CONNECTION, SEC_WEBSOCKET_ACCEPT, SEC_WEBSOCKET_KEY, SEC_WEBSOCKET_VERSION, UPGRADE},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, join},
    time::timeout,
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        self, Message,
        handshake::{client::generate_key, derive_accept_key},
        protocol::{Role, WebSocketConfig},
    },
};
use tokio_util::io::{CopyToBytes, SinkWriter, StreamReader};
use url::Url;

pub type Socket = WebSocketStream<Upgraded>;

const PATIENCE: Duration = Duration::from_secs(10);
/// The other side of the socket is not trusted, so it can't make us keep more than this.
const LARGEST: usize = 256 * 1024;

/// Opens a WebSocket at an `http` or `https` address.
pub async fn dial(http: &Client, address: Url, token: Option<&str>) -> Result<Socket> {
    let key = generate_key();
    let mut request = http
        .get(address)
        .header(CONNECTION, "Upgrade")
        .header(UPGRADE, "websocket")
        .header(SEC_WEBSOCKET_VERSION, "13")
        .header(SEC_WEBSOCKET_KEY, &key);
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let response = timeout(PATIENCE, request.send()).await.map_err(|_| offline("It doesn't answer."))?;
    let response = response.map_err(|error| offline(&error.without_url().to_string()))?;
    match response.status() {
        StatusCode::SWITCHING_PROTOCOLS => {}
        StatusCode::NOT_FOUND => return Err(Error::not_found("hub_offline", "The hub is not connected.")),
        status => return Err(offline(&format!("It answered {status}."))),
    }
    let accepted = response.headers().get(SEC_WEBSOCKET_ACCEPT).map(|value| value.as_bytes().to_vec());
    if accepted != Some(derive_accept_key(key.as_bytes()).into()) {
        return Err(offline("This is not a relay."));
    }
    let upgraded = response.upgrade().await.map_err(|error| offline(&error.to_string()))?;
    let limits = WebSocketConfig::default().max_message_size(Some(LARGEST)).max_frame_size(Some(LARGEST));
    Ok(WebSocketStream::from_raw_socket(upgraded, Role::Client, Some(limits)).await)
}

fn offline(message: &str) -> Error {
    Error::not_found("relay_unavailable", format!("The relay can't be reached. {message}"))
}

/// The two directions of a connection as bytes.
pub trait Bytes: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Bytes for T {}

pub fn bytes(socket: Socket) -> impl Bytes {
    let (sink, stream) = socket.split();
    let read = stream.filter_map(|message| {
        ready(match message {
            Ok(Message::Binary(bytes)) => Some(Ok(bytes)),
            // Answered by the library.
            Ok(_) => None,
            Err(error) => Some(Err(io::Error::other(error))),
        })
    });
    let write = sink.with(|bytes| ready(Ok::<_, tungstenite::Error>(Message::Binary(bytes))));
    let write = SinkWriter::new(CopyToBytes::new(write.sink_map_err(io::Error::other)));
    join(StreamReader::new(read), write)
}
