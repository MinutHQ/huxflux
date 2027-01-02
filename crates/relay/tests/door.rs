//! Strangers who come to the web address of a hub.

use std::sync::Arc;

use huxflux_relay::{Door, Limits, Relay, routes, serve_strangers};
use huxflux_tunnel::{Bytes, Socket, bytes, dial};
use reqwest::Client;
use rustls::{
    AlertDescription, ClientConfig, Error as TlsError, RootCertStore, ServerConfig,
    crypto::aws_lc_rs::default_provider,
    pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName},
};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};
use tokio_rustls::{TlsAcceptor, TlsConnector, client::TlsStream};
use url::Url;

use crate::support::{SOON, field, next};

const TOKEN: &str = "a token that is long enough to be one";

struct Place {
    http: Client,
    url: String,
    /// Where strangers come.
    door: String,
    relay: Relay,
}

impl Place {
    async fn start(limits: Limits, door: Door) -> Self {
        let relay = Relay::new(Limits { names: Some("hubs.test".parse().unwrap()), ..limits });
        let (web, entrance) = (
            TcpListener::bind("127.0.0.1:0").await.unwrap(),
            TcpListener::bind("127.0.0.1:0").await.unwrap(),
        );
        let url = format!("http://{}/v1", web.local_addr().unwrap());
        let at = entrance.local_addr().unwrap().to_string();
        let app = routes(relay.clone());
        tokio::spawn(async move { axum::serve(web, app).await });
        tokio::spawn(serve_strangers(entrance, relay.clone(), door));
        Self { http: Client::builder().no_proxy().build().unwrap(), url, door: at, relay }
    }

    async fn dial(&self, path: &str) -> Socket {
        let token = (path == "hub").then_some(TOKEN);
        dial(&self.http, format!("{}/{path}", self.url).parse::<Url>().unwrap(), token).await.unwrap()
    }

    /// A hub that lets strangers come, with its name.
    async fn hub(&self) -> (Socket, String) {
        let mut hub = self.dial("hub").await;
        say(&mut hub, true).await;
        let told: Value = serde_json::from_str(&next(&mut hub).await.unwrap()).unwrap();
        let address: Url = field(&told, "address").parse().unwrap();
        (hub, address.host_str().unwrap().to_owned())
    }

    /// The hub's half of the next connection of a stranger.
    async fn accept(&self, hub: &mut Socket) -> Box<dyn Bytes> {
        let news: Value = serde_json::from_str(&next(hub).await.unwrap()).unwrap();
        Box::new(bytes(self.dial(&format!("accept/{}", field(&news, "outside"))).await))
    }

    async fn come(&self) -> TcpStream {
        TcpStream::connect(&self.door).await.unwrap()
    }
}

async fn say(hub: &mut Socket, outside: bool) {
    let said = json!({ "outside": outside }).to_string();
    futures_util::SinkExt::send(hub, tokio_tungstenite::tungstenite::Message::text(said)).await.unwrap();
}

/// A certificate for this name, and how a hub uses it.
fn certificate(name: &str) -> (CertificateDer<'static>, TlsAcceptor) {
    let made = rcgen::generate_simple_self_signed([name.to_owned()]).unwrap();
    let certificate = made.cert.der().clone();
    let config = ServerConfig::builder_with_provider(Arc::new(default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth();
    let key = PrivatePkcs8KeyDer::from(made.signing_key.serialize_der());
    let config = config.with_single_cert(vec![certificate.clone()], key.into()).unwrap();
    (certificate, TlsAcceptor::from(Arc::new(config)))
}

async fn connect(
    io: TcpStream,
    name: &str,
    trusted: Option<CertificateDer<'static>>,
) -> Result<TlsStream<TcpStream>, TlsError> {
    let mut roots = RootCertStore::empty();
    if let Some(trusted) = trusted {
        roots.add(trusted).unwrap();
    }
    let config = ClientConfig::builder_with_provider(Arc::new(default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = ServerName::try_from(name.to_owned()).unwrap();
    let connected = timeout(SOON, TlsConnector::from(Arc::new(config)).connect(name, io)).await.unwrap();
    connected.map_err(|error| error.downcast::<TlsError>().unwrap_or(TlsError::HandshakeNotComplete))
}

const UNKNOWN: Option<TlsError> = Some(TlsError::AlertReceived(AlertDescription::UnrecognisedName));
const NO_ROOM: Option<TlsError> = Some(TlsError::AlertReceived(AlertDescription::InternalError));

async fn is_closed(io: &mut (impl AsyncReadExt + Unpin)) -> bool {
    timeout(SOON, io.read(&mut [0; 1])).await.unwrap().unwrap_or(0) == 0
}

#[tokio::test]
async fn the_encryption_ends_at_the_hub() {
    let place = Place::start(Limits::default(), Door::default()).await;
    let (mut hub, name) = place.hub().await;
    let (trusted, acceptor) = certificate(&name);
    let serve = async {
        let mut io = acceptor.accept(place.accept(&mut hub).await).await.unwrap();
        let mut long = vec![0; 1_000_000];
        io.read_exact(&mut long).await.unwrap();
        io.write_all(&long).await.unwrap();
        io.shutdown().await.unwrap();
    };
    let visit = async {
        let mut io = connect(place.come().await, &name, Some(trusted)).await.unwrap();
        let sent: Vec<u8> = (0..1_000_000_u32).map(|number| number.to_le_bytes()[0]).collect();
        let (mut read, mut write) = tokio::io::split(&mut io);
        let mut received = Vec::new();
        let (sending, receiving) = tokio::join!(write.write_all(&sent), read.read_to_end(&mut received));
        sending.unwrap();
        receiving.unwrap();
        assert!(received == sent);
    };
    timeout(SOON, async { tokio::join!(serve, visit) }).await.unwrap();
}

#[tokio::test]
async fn only_a_hub_that_wants_strangers_and_is_there_gets_them() {
    let place = Place::start(Limits::default(), Door::default()).await;
    let unknown = async |name: &str| {
        let refused = connect(place.come().await, name, None).await.err();
        assert_eq!(refused, UNKNOWN, "{name}");
    };
    let (mut hub, name) = place.hub().await;
    for wrong in ["127.0.0.1", "relay.test", "hubs.test", "x.hubs.test", &format!("x.{name}")] {
        unknown(wrong).await;
    }
    let mut open = place.come().await;
    let (_, acceptor) = certificate(&name);
    let config = ClientConfig::builder_with_provider(Arc::new(default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(RootCertStore::empty())
        .with_no_client_auth();
    let mut client =
        rustls::ClientConnection::new(Arc::new(config), name.clone().try_into().unwrap()).unwrap();
    let mut hello = Vec::new();
    client.write_tls(&mut hello).unwrap();
    open.write_all(&hello).await.unwrap();
    let mut half = place.accept(&mut hub).await;
    let mut received = vec![0; hello.len()];
    timeout(SOON, half.read_exact(&mut received)).await.unwrap().unwrap();
    assert!(received == hello, "nothing is added or left out");
    say(&mut hub, false).await;
    assert!(is_closed(&mut open).await && is_closed(&mut half).await, "who is there has to go too");
    unknown(&name).await;
    say(&mut hub, true).await;
    next(&mut hub).await.unwrap();
    let come = connect(place.come().await, &name, None);
    let serve = async { acceptor.accept(place.accept(&mut hub).await).await.is_err() };
    let (refused, _) = tokio::join!(come, serve);
    assert!(matches!(refused.err(), Some(TlsError::InvalidCertificate(_))), "now the hub answers again");
    drop(hub);
    while place.relay_knows(&name).await {}
    unknown(&name).await;
}

impl Place {
    async fn relay_knows(&self, name: &str) -> bool {
        let refused = connect(self.come().await, name, None).await.err();
        refused != UNKNOWN
    }
}

#[tokio::test]
async fn other_names_go_elsewhere_unchanged() {
    let elsewhere = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let others = Some(elsewhere.local_addr().unwrap().to_string());
    let place = Place::start(Limits::default(), Door { others, ..Door::default() }).await;
    let (trusted, acceptor) = certificate("relay.test");
    let serve = async {
        let (io, _) = elsewhere.accept().await.unwrap();
        let mut io = acceptor.accept(io).await.unwrap();
        io.write_all(b"the relay itself").await.unwrap();
        io.shutdown().await.unwrap();
    };
    let visit = async {
        let mut io = connect(place.come().await, "relay.test", Some(trusted)).await.unwrap();
        let mut text = String::new();
        io.read_to_string(&mut text).await.unwrap();
        assert_eq!(text, "the relay itself");
    };
    timeout(SOON, async { tokio::join!(serve, visit) }).await.unwrap();
    let away = connect(place.come().await, "gone.hubs.test", None).await.err();
    assert_eq!(away, UNKNOWN, "a hub's name never goes elsewhere");
}

#[tokio::test]
async fn strangers_can_not_take_all_the_room() {
    let limits = Limits { visitors: 2, ..Limits::default() };
    let place = Place::start(limits, Door { each_address: 3, others: None }).await;
    let (mut hub, name) = place.hub().await;
    let start = |io| {
        let name = name.clone();
        tokio::spawn(async move { connect(io, &name, None).await.err() })
    };
    let (first, second) = (start(place.come().await), start(place.come().await));
    let (one, _two) = (place.accept(&mut hub).await, place.accept(&mut hub).await);
    assert_eq!(start(place.come().await).await.unwrap(), NO_ROOM);
    let app = dial(
        &place.http,
        format!("{}/connect/{}", place.url, huxflux_kernel::hash_secret(TOKEN)).parse().unwrap(),
        None,
    );
    assert!(app.await.is_ok(), "apps have their own room");
    drop(one);
    assert!(timeout(SOON, first).await.unwrap().unwrap().is_some());
    place.relay.stop();
    assert!(timeout(SOON, second).await.unwrap().unwrap().is_some(), "they end with the relay");
}

#[tokio::test]
async fn one_address_can_not_take_all_the_room() {
    let place = Place::start(Limits::default(), Door { each_address: 1, others: None }).await;
    let (mut hub, name) = place.hub().await;
    let io = place.come().await;
    let known = name.clone();
    let _first = tokio::spawn(async move { connect(io, &known, None).await.err() });
    let _half = place.accept(&mut hub).await;
    let refused = connect(place.come().await, &name, None).await.err();
    assert_eq!(refused, NO_ROOM);
}

#[tokio::test]
async fn a_relay_without_a_domain_says_so() {
    let relay = Relay::new(Limits::default());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url: Url = format!("http://{}/v1/hub", listener.local_addr().unwrap()).parse().unwrap();
    tokio::spawn(async move { axum::serve(listener, routes(relay)).await });
    let http = Client::builder().no_proxy().build().unwrap();
    let mut hub = dial(&http, url, Some(TOKEN)).await.unwrap();
    say(&mut hub, true).await;
    assert_eq!(next(&mut hub).await.unwrap(), r#"{"address":null}"#);
}
