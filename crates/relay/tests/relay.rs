use std::time::Duration;

use futures_util::StreamExt;
use huxflux_kernel::{Error, hash_secret};
use huxflux_relay::{Limits, Relay, routes};
use huxflux_tunnel::{Socket, bytes, dial};
use reqwest::Client;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::timeout,
};
use tokio_tungstenite::tungstenite::Message;
use url::Url;

const TOKEN: &str = "a token that is long enough to be one";
const SOON: Duration = Duration::from_secs(10);

struct Server {
    http: Client,
    url: String,
    relay: Relay,
}

impl Server {
    async fn start(limits: Limits) -> Self {
        let relay = Relay::new(limits);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let app = routes(relay.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        Self { http: Client::builder().no_proxy().build().unwrap(), url, relay }
    }

    async fn dial(&self, path: &str, token: Option<&str>) -> Result<Socket, Error> {
        dial(&self.http, format!("{}/{path}", self.url).parse::<Url>().unwrap(), token).await
    }

    async fn app(&self) -> Result<Socket, Error> {
        self.dial(&format!("connect/{}", hash_secret(TOKEN)), None).await
    }

    /// The hub's half of the next connection.
    async fn accept(&self, hub: &mut Socket) -> Socket {
        let name = next(hub).await.unwrap();
        self.dial(&format!("accept/{name}"), None).await.unwrap()
    }
}

/// The next text, or `None` once the connection has ended.
async fn next(socket: &mut Socket) -> Option<String> {
    loop {
        match timeout(SOON, socket.next()).await.unwrap() {
            Some(Ok(Message::Text(text))) => return Some(text.to_string()),
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
            _ => return None,
        }
    }
}

#[tokio::test]
async fn it_passes_everything_on_unchanged_in_both_directions() {
    let server = Server::start(Limits::default()).await;
    let mut hub = server.dial("hub", Some(TOKEN)).await.unwrap();
    let app = server.app().await.unwrap();
    let (mut at_app, mut at_hub) = (bytes(app), bytes(server.accept(&mut hub).await));
    let long: Vec<u8> = (0..3_000_000_u32).map(|number| number.to_le_bytes()[0]).collect();
    let send = async {
        for part in long.chunks(16 * 1024) {
            at_app.write_all(part).await.unwrap();
        }
        at_app.flush().await.unwrap();
        let mut answer = [0; 4];
        at_app.read_exact(&mut answer).await.unwrap();
        answer
    };
    let receive = async {
        let mut received = vec![0; long.len()];
        at_hub.read_exact(&mut received).await.unwrap();
        at_hub.write_all(b"done").await.unwrap();
        at_hub.flush().await.unwrap();
        received
    };
    let (answer, received) = timeout(SOON, async { tokio::join!(send, receive) }).await.unwrap();
    assert_eq!(&answer, b"done");
    assert!(received == long);
    drop(at_hub);
    assert_eq!(timeout(SOON, at_app.read(&mut [0; 1])).await.unwrap().unwrap_or(0), 0);
}

#[tokio::test]
async fn a_hub_that_is_not_there_is_said_at_once() {
    let server = Server::start(Limits::default()).await;
    assert_eq!(server.app().await.unwrap_err().code(), "hub_offline");
    let hub = server.dial("hub", Some(TOKEN)).await.unwrap();
    server.app().await.unwrap();
    drop(hub);
    let gone = async {
        while server.app().await.is_ok() {
            tokio::task::yield_now().await;
        }
    };
    timeout(SOON, gone).await.unwrap();
}

#[tokio::test]
async fn nobody_reaches_a_hub_or_takes_its_place_by_guessing() {
    let server = Server::start(Limits::default()).await;
    let mut hub = server.dial("hub", Some(TOKEN)).await.unwrap();
    for (path, token) in
        [("connect/guess", None), ("accept/guess", None), ("hub", None), ("hub", Some("short"))]
    {
        assert!(server.dial(path, token).await.is_err(), "{path}");
    }
    let _app = server.app().await.unwrap();
    let name = next(&mut hub).await.unwrap();
    let path = format!("accept/{name}");
    let _half = server.dial(&path, None).await.unwrap();
    assert!(server.dial(&path, None).await.is_err(), "each name works once");
}

#[tokio::test]
async fn connections_go_on_when_the_hub_registers_again_and_end_with_the_relay() {
    let server = Server::start(Limits::default()).await;
    let mut hub = server.dial("hub", Some(TOKEN)).await.unwrap();
    let app = server.app().await.unwrap();
    let (mut at_app, mut at_hub) = (bytes(app), bytes(server.accept(&mut hub).await));
    let mut again = server.dial("hub", Some(TOKEN)).await.unwrap();
    assert_eq!(next(&mut hub).await, None);
    at_app.write_all(b"still here").await.unwrap();
    at_app.flush().await.unwrap();
    let mut text = [0; 10];
    timeout(SOON, at_hub.read_exact(&mut text)).await.unwrap().unwrap();
    assert_eq!(&text, b"still here");
    server.relay.stop();
    assert_eq!(next(&mut again).await, None);
    assert_eq!(timeout(SOON, at_app.read(&mut text)).await.unwrap().unwrap_or(0), 0);
}
