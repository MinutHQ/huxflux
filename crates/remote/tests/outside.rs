//! The hub's web address, through a real relay and with an issuer of certificates on this computer.

use std::{collections::BTreeSet, convert::Infallible, future::pending, time::Duration};

use axum::{
    Router,
    body::{Body, Bytes},
    extract::Path,
    http::HeaderMap,
    routing::any,
};
use futures_util::{StreamExt, stream};
use huxflux_access::{Rights, add_connection};
use huxflux_kernel::Supervisor;
use huxflux_profiles::Access;
use huxflux_protocol::{AccessLevel, Browser, Event, RunsIn};
use huxflux_remote::{Admitted, Outside, OutsideState, Remote, outside, serve, set_outside, use_relay};
use huxflux_store::{Clock, Replay, Store};
use huxflux_testkit::{Client, Port, WebAddresses};
use huxflux_web::Web;
use jiff::Timestamp;
use reqwest::Method;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::{
    net::TcpListener,
    task::JoinHandle,
    time::{sleep, timeout},
};

use crate::support::{User, new_remote};

const SOON: Duration = Duration::from_secs(20);
const DAY: Duration = Duration::from_hours(24);

struct Hub {
    store: Store,
    clock: Clock,
    remote: Remote,
    serving: JoinHandle<()>,
    places: WebAddresses,
    _folder: TempDir,
}

/// Says what arrived, so that a test sees what the hub's features would.
fn api() -> Router {
    let say = async |headers: HeaderMap, content: Bytes| {
        let header = |name: &str| headers.get(name).map(|value| value.to_str().unwrap().to_owned());
        json!({ "host": header("host"), "proto": header("x-forwarded-proto"), "size": content.len() })
            .to_string()
    };
    let endless = async || {
        let first = stream::once(async { Ok::<_, Infallible>("event: hello\ndata: {}\n\n") });
        Body::from_stream(first.chain(stream::once(pending())))
    };
    Router::new()
        .route("/mcp", any(say))
        .route("/a2a/{what}", any(say))
        .route("/a2a/tasks/{id}", any(async |Path(id): Path<String>| id))
        .route("/a2a/stream", any(endless))
        .route("/.well-known/agent-card.json", any(say))
        .route("/v1/tasks", any(say))
        .route("/a2a", any(say))
}

fn start(store: &Store, remote: &Remote) -> JoinHandle<()> {
    let admitted = Admitted { machines: |_| Ok(vec![]), topic: "none" };
    tokio::spawn(serve(Web::new(store.clone()), remote.clone(), api(), admitted, std::sync::Arc::new(())))
}

impl Hub {
    /// With a relay and the web address turned on.
    async fn new(places: WebAddresses) -> Self {
        let folder = TempDir::new().unwrap();
        let migrations = [huxflux_access::MIGRATIONS, huxflux_remote::MIGRATIONS].concat();
        let clock = Clock::stopped_at(Timestamp::now());
        let file = folder.path().join("hub.db");
        let (store, service) = Store::open_with_clock(&file, &migrations, clock.clone()).unwrap();
        tokio::spawn(Supervisor::new(Duration::from_secs(5)).with(service).run(pending()));
        let (remote, relay) = (new_remote(), places.relay.clone());
        store.write(move |tx| use_relay(tx, User, Some(&relay))).await.unwrap();
        let hub = Self { serving: start(&store, &remote), store, clock, remote, places, _folder: folder };
        hub.set(true).await;
        hub
    }

    async fn set(&self, is_on: bool) {
        let issuer = self.places.issuer.directory.clone();
        self.store.write(move |tx| set_outside(tx, User, is_on, Some(&issuer))).await.unwrap();
    }

    fn restart(&mut self) {
        self.serving.abort();
        self.remote = new_remote();
        self.serving = start(&self.store, &self.remote);
    }

    async fn outside(&self) -> Outside {
        let (remote, now) = (self.remote.clone(), self.clock.now().as_millisecond());
        self.store.read(move |connection| outside(connection, &remote, now)).await.unwrap()
    }

    async fn until(&self, wanted: impl Fn(&Outside) -> bool) -> Outside {
        let waiting = async {
            loop {
                let outside = self.outside().await;
                if wanted(&outside) {
                    return outside;
                }
                sleep(Duration::from_millis(5)).await;
            }
        };
        let done = timeout(SOON, waiting).await.ok();
        assert!(done.is_some(), "{:?}", self.outside().await);
        done.unwrap()
    }

    /// Waits until this many orders have come to the issuer and the last one has failed.
    async fn until_failed(&self, orders: usize) -> String {
        self.until(|outside| self.places.issuer.orders() >= orders && outside.problem.is_some()).await;
        // For one more, which would be wrong.
        sleep(Duration::from_millis(100)).await;
        let outside = self.until(|outside| outside.problem.is_some()).await;
        assert_eq!(self.places.issuer.orders(), orders);
        outside.problem.unwrap()
    }

    async fn until_open(&self) -> Outside {
        self.until(|outside| outside.state == OutsideState::Open).await
    }

    /// A key of a connection.
    async fn key(&self) -> String {
        let rights = Rights {
            repositories: BTreeSet::new(),
            machines: BTreeSet::new(),
            harnesses: BTreeSet::from(["claude".into()]),
            access: Access {
                runs_in: RunsIn::Machine,
                level: AccessLevel::Limited,
                profile: None,
                browser: Browser::None,
            },
            workers: 1,
            tokens: 1,
            projects: false,
            answers_permissions: false,
            callbacks: BTreeSet::new(),
        };
        self.store.write(move |tx| add_connection(tx, User, "planner", None, rights)).await.unwrap().1
    }

    fn client(&self, outside: &Outside, key: Option<&str>) -> Client {
        self.places.client(outside.address.as_deref().unwrap(), key)
    }
}

async fn status(client: &Client, path: &str) -> u16 {
    client.request(Method::POST, path).body("x".repeat(100)).send().await.unwrap().status().as_u16()
}

#[tokio::test]
async fn only_what_is_for_outside_agents_answers_and_only_with_a_key() {
    let hub = Hub::new(WebAddresses::start().await).await;
    let outside = hub.until_open().await;
    let key = hub.key().await;
    let (stranger, known) = (hub.client(&outside, None), hub.client(&outside, Some(&key)));
    let card = stranger.request(Method::GET, "/.well-known/agent-card.json");
    // As a stranger could lie.
    let card =
        card.header("x-forwarded-proto", "ftp").header("host", "elsewhere.example").send().await.unwrap();
    let card: Value = serde_json::from_str(&card.text().await.unwrap()).unwrap();
    let host = outside.address.as_deref().unwrap().trim_start_matches("https://");
    assert_eq!(card, json!({ "host": host, "proto": "https", "size": 0 }));
    for path in ["/mcp", "/a2a/message:send"] {
        assert_eq!(status(&known, path).await, 200, "{path}");
        assert_eq!(status(&stranger, path).await, 401, "{path}");
        assert_eq!(status(&hub.client(&outside, Some("wrong")), path).await, 401, "{path}");
    }
    let task = known.request(Method::GET, "/a2a/tasks/one:subscribe").send().await.unwrap();
    assert_eq!(task.text().await.unwrap(), "one:subscribe");
    for path in ["/", "/v1/tasks", "/a2a", "/mcp/", "/mcp/v1", "//v1/tasks", "/.well-known/x"] {
        assert_eq!(status(&known, path).await, 404, "{path}");
    }
    let news = hub.store.events_after(0, 1000).await.unwrap();
    let is_open = |event: &Event| event.kind == "remote.outside_changed" && event.data["state"] == "open";
    assert!(matches!(news, Replay::Events(news) if news.iter().any(is_open)));
}

#[tokio::test]
async fn a_relay_without_names_says_so() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = format!("http://{}/", listener.local_addr().unwrap());
    let app = huxflux_relay::routes(huxflux_relay::Relay::new(huxflux_relay::Limits::default()));
    tokio::spawn(async move { axum::serve(listener, app).await });
    let mut places = WebAddresses::start().await;
    places.relay = relay;
    let hub = Hub::new(places).await;
    let outside = hub.until(|outside| outside.state != OutsideState::Connecting).await;
    assert_eq!((outside.state, outside.address), (OutsideState::NotOffered, None));
    assert_eq!(hub.places.issuer.accounts(), 0);
}

#[tokio::test]
async fn the_relay_can_not_read_what_passes_through_it() {
    let hub = Hub::new(WebAddresses::start().await).await;
    let outside = hub.until_open().await;
    let key = hub.key().await;
    let secret = "a secret that only the hub may read";
    let request = hub.client(&outside, Some(&key)).request(Method::POST, "/mcp").body(secret);
    assert!(request.send().await.unwrap().text().await.unwrap().contains("\"size\":35"));
    let heard = hub.places.heard();
    let contains = |text: &str| heard.windows(text.len()).any(|part| part == text.as_bytes());
    let name = outside.address.as_deref().unwrap().trim_start_matches("https://").split(':').next().unwrap();
    assert!(contains(name), "the name is all that it can read");
    for hidden in [&key, secret, "authorization", "/mcp", "size"] {
        assert!(!contains(hidden), "{hidden}");
    }
}

#[tokio::test]
async fn turning_it_off_ends_what_is_open_and_on_again_needs_no_new_certificate() {
    let hub = Hub::new(WebAddresses::start().await).await;
    let outside = hub.until_open().await;
    let client = hub.client(&outside, Some(&hub.key().await));
    let mut news = client.request(Method::GET, "/a2a/stream").send().await.unwrap();
    assert_eq!(news.chunk().await.unwrap().unwrap(), "event: hello\ndata: {}\n\n");
    hub.set(false).await;
    assert!(!matches!(timeout(SOON, news.chunk()).await.unwrap(), Ok(Some(_))));
    assert_eq!(hub.outside().await.state, OutsideState::Off);
    assert!(client.request(Method::GET, "/a2a/x").send().await.is_err());
    hub.set(true).await;
    let again = hub.until_open().await;
    assert_eq!((again.address, again.certificates), (outside.address.clone(), outside.certificates.clone()));
    // The relay may hear a moment later that strangers may come again.
    let reached = async {
        while client.request(Method::GET, "/a2a/x").send().await.is_err() {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, reached).await.unwrap();
    assert_eq!(hub.places.issuer.orders(), 1);
}

#[tokio::test]
async fn it_renews_only_when_that_is_due_also_after_the_hub_was_away() {
    let places = WebAddresses::start().await;
    places.issuer.set_valid(1, 200);
    let mut hub = Hub::new(places).await;
    let first = hub.until_open().await;
    hub.clock.advance(100 * DAY);
    hub.restart();
    assert_eq!(hub.until_open().await.certificates, first.certificates, "it uses the one it has");
    assert_eq!(hub.places.issuer.orders(), 1);
    hub.clock.advance(50 * DAY);
    hub.restart();
    let both = hub.until(|outside| outside.certificates.len() == 2).await;
    assert!(both.certificates.contains(&first.certificates[0]), "for a look into the public lists");
    assert_eq!((hub.places.issuer.orders(), hub.places.issuer.accounts()), (2, 1));
    assert_eq!(status(&hub.client(&both, Some(&hub.key().await)), "/mcp").await, 200);
}

#[tokio::test]
async fn a_certificate_that_has_ended_is_not_shown_to_anybody() {
    let places = WebAddresses::start().await;
    let mut hub = Hub::new(places).await;
    let outside = hub.until_open().await;
    let key = hub.key().await;
    assert_eq!(status(&hub.client(&outside, Some(&key)), "/mcp").await, 200);
    hub.places.issuer.set_limited(true);
    hub.clock.advance(91 * DAY);
    // A new client, because an open connection stays.
    let client = hub.client(&outside, Some(&key));
    assert!(client.request(Method::GET, "/mcp").send().await.is_err());
    hub.restart();
    let limited = hub.until(|outside| outside.problem.is_some()).await;
    assert_eq!(limited.state, OutsideState::Preparing);
    assert!(limited.problem.unwrap().contains("too many certificates"));
}

#[tokio::test]
async fn it_asks_the_issuer_less_and_less_often() {
    let places = WebAddresses::start().await;
    let nowhere = Port::hold();
    places.issuer.names_lead_to(nowhere.address);
    let mut hub = Hub::new(places).await;
    let problem = hub.until_failed(1).await;
    assert!(problem.contains("could not check the address"), "{problem}");
    for (minutes, orders) in [(0, 1), (14, 1), (2, 2), (58, 2), (3, 3), (300, 3), (61, 4)] {
        hub.clock.advance(Duration::from_mins(minutes));
        hub.restart();
        hub.until_failed(orders).await;
    }
    // The user doesn't wait.
    hub.places.issuer.names_lead_to(hub.places.address);
    hub.set(true).await;
    assert_eq!(hub.until_open().await.problem, None);
}

#[tokio::test]
async fn a_hub_that_stops_in_the_middle_does_not_ask_again_at_once() {
    let places = WebAddresses::start().await;
    // It takes connections and never says anything.
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    places.issuer.names_lead_to(silent.local_addr().unwrap());
    let mut hub = Hub::new(places).await;
    timeout(SOON, silent.accept()).await.unwrap().unwrap();
    for _ in 0..4 {
        hub.restart();
        assert_eq!(hub.until_failed(1).await, "The last try was interrupted.");
    }
    // All these restarts together count as one failure.
    hub.clock.advance(Duration::from_mins(16));
    hub.restart();
    timeout(SOON, silent.accept()).await.unwrap().unwrap();
    assert_eq!(hub.places.issuer.orders(), 2);
}

#[tokio::test]
async fn turning_it_on_again_does_not_interrupt_a_try() {
    let places = WebAddresses::start().await;
    let slow = TcpListener::bind("127.0.0.1:0").await.unwrap();
    places.issuer.names_lead_to(slow.local_addr().unwrap());
    let hub = Hub::new(places).await;
    let (looking, _) = timeout(SOON, slow.accept()).await.unwrap().unwrap();
    hub.set(true).await;
    drop((looking, slow));
    let problem = hub.until_failed(1).await;
    assert!(problem.contains("could not check the address"), "{problem}");
}
