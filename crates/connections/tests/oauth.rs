//! How another system signs in, and what a stranger can't do there. `sdk.rs` does the same with official clients.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use crate::support::{User, World, receiver::trusting, rights, stream::Stream};
use axum::{Router, http::Uri, response::IntoResponse};
use huxflux_access::{allow_connect, connect_requests, decline_connect};
use huxflux_connections::ConnectService;
use huxflux_files::uses_of;
use huxflux_kernel::{FileHash, Service};
use huxflux_testkit::{Client, SecurePort};
use reqwest::{Response, redirect::Policy};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use url::Url;

const PICTURE: &[u8] = b"\x89PNG\r\n\x1a\nrest";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
/// From RFC 7636, like the verifier.
const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
const BACK: &str = "https://agents.example/back";

/// Another system, whose document is at home there.
struct System {
    id: String,
    document: Arc<Mutex<Value>>,
    hub: String,
    http: reqwest::Client,
}

impl System {
    async fn new(world: &mut World) -> Self {
        let port = SecurePort::open().await;
        world.outbound = trusting(&port);
        let home = format!("https://localhost:{}", port.port());
        let id = format!("{home}/client.json");
        let document = json!({
            "client_id": id, "client_name": "Agents <b>", "redirect_uris": [BACK], "logo_uri": format!("{home}/logo"),
        });
        let document = Arc::new(Mutex::new(document));
        let shared = Arc::clone(&document);
        let serve = async move |uri: Uri| match uri.path() {
            "/logo" => PICTURE.into_response(),
            _ => shared.lock().unwrap().to_string().into_response(),
        };
        tokio::spawn(async move { axum::serve(port, Router::new().fallback(serve)).await });
        let http = reqwest::Client::builder().no_proxy().redirect(Policy::none()).build().unwrap();
        Self { id, document, hub: world.address().await, http }
    }

    /// The query that it sends the browser with, and what is different in it.
    fn start(&self, changes: &[(&str, &str)]) -> Url {
        let mut all = vec![
            ("client_id", self.id.as_str()),
            ("redirect_uri", BACK),
            ("response_type", "code"),
            ("code_challenge", CHALLENGE),
            ("code_challenge_method", "S256"),
            ("state", "a&b"),
        ];
        for change in changes {
            all.retain(|(name, _)| *name != change.0);
            all.push(*change);
        }
        Url::parse_with_params(&format!("{}/oauth/authorize", self.hub), all).unwrap()
    }

    async fn get(&self, address: impl AsRef<str>) -> Response {
        self.http.get(address.as_ref()).send().await.unwrap()
    }

    /// Returns the address of the page that waits.
    async fn begin(&self, changes: &[(&str, &str)]) -> String {
        let answer = self.get(self.start(changes)).await;
        assert_eq!(answer.status(), 303);
        format!("{}{}", self.hub, answer.headers()["location"].to_str().unwrap())
    }

    async fn post(&self, path: &str, fields: &[(&str, &str)]) -> (u16, Value) {
        let body = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(fields).finish();
        let answer = self.http.post(format!("{}/oauth/{path}", self.hub)).body(body).send().await.unwrap();
        let status = answer.status().as_u16();
        if path == "token" {
            assert_eq!(answer.headers()["cache-control"], "no-store");
        }
        (status, serde_json::from_str(&answer.text().await.unwrap()).unwrap_or_default())
    }

    async fn trade(&self, code: &str) -> (u16, Value) {
        let fields = [
            ("grant_type", "authorization_code"),
            ("code", code),
            ("client_id", &self.id),
            ("redirect_uri", BACK),
            ("code_verifier", VERIFIER),
        ];
        self.post("token", &fields).await
    }

    /// Everything up to an access of its own.
    async fn signed_in(&self, world: &World) -> Value {
        let page = self.begin(&[]).await;
        world.allows(&self.get(&page).await.text().await.unwrap()).await;
        let back: Url = self.get(&page).await.headers()["location"].to_str().unwrap().parse().unwrap();
        self.trade(&back.query_pairs().next().unwrap().1).await.1
    }

    async fn tasks(&self, token: &Value) -> u16 {
        let request = self.http.get(format!("{}/a2a/tasks", self.hub)).header("a2a-version", "1.0");
        request.bearer_auth(token.as_str().unwrap()).send().await.unwrap().status().as_u16()
    }
}

impl World {
    async fn allows(&self, page: &str) {
        let (_, rest) = page.split_once("<strong>").unwrap();
        let code = rest.get(..4).unwrap().to_owned();
        let rights = rights(self.machine);
        let allow = move |tx: &mut huxflux_store::Tx<'_>| {
            let request = connect_requests(tx.connection())?.remove(0);
            allow_connect(tx, User, request.id, &code, (&request.name, request.picture, rights))
        };
        self.run(allow).await.unwrap();
    }
}

#[tokio::test]
async fn a_system_signs_in_and_out_as_oauth_describes_it() {
    let mut world = World::new().await;
    let system = System::new(&mut world).await;
    let page = system.begin(&[]).await;
    let waiting = world.hub.read(connect_requests).await;
    let home = Url::parse(&system.id).unwrap();
    assert_eq!(waiting[0].address, Some(format!("localhost:{}", home.port().unwrap())));
    assert_eq!((waiting[0].name.as_str(), waiting[0].returns_to.as_str()), ("Agents b", "agents.example"));
    assert_eq!(waiting[0].picture, Some(FileHash::of(PICTURE)));

    let shown = system.get(&page).await;
    assert_eq!((shown.status().as_u16(), &shown.headers()["refresh"]), (200, &"2".parse().unwrap()));
    let policy = shown.headers()["content-security-policy"].to_str().unwrap().to_owned();
    assert!(policy.contains("default-src 'none'") && policy.contains("frame-ancestors 'none'"), "{policy}");
    assert_eq!(shown.headers()["referrer-policy"], "no-referrer");
    world.allows(&shown.text().await.unwrap()).await;

    let back = system.get(&page).await;
    let back: Url = back.headers()["location"].to_str().unwrap().parse().unwrap();
    let said: Vec<_> = back.query_pairs().into_owned().collect();
    assert_eq!(said[1..], [("iss".into(), system.hub.clone()), ("state".into(), "a&b".into())]);
    let (status, tokens) = system.trade(&said[0].1).await;
    assert_eq!((status, &tokens["token_type"], &tokens["expires_in"]), (200, &json!("Bearer"), &json!(3600)));
    assert_eq!(system.tasks(&tokens["access_token"]).await, 200);

    let refresh = tokens["refresh_token"].as_str().unwrap();
    let renew = [("grant_type", "refresh_token"), ("refresh_token", refresh), ("client_id", &system.id)];
    let (status, next) = system.post("token", &renew).await;
    assert_eq!((status, system.tasks(&next["access_token"]).await), (200, 200));
    let token = next["access_token"].as_str().unwrap();
    assert_eq!(system.post("revoke", &[("token", token), ("client_id", &system.id)]).await.0, 200);
    assert_eq!(system.tasks(&next["access_token"]).await, 401);
    let (status, refused) = system.post("token", &renew).await;
    assert_eq!((status, &refused["error"]), (400, &json!("invalid_grant")));
}

#[tokio::test]
async fn a_wrong_request_stays_in_the_browser_and_never_reaches_the_user() {
    let mut world = World::new().await;
    let system = System::new(&mut world).await;
    let twice = format!("{}&state=c", system.start(&[]));
    let mut wrong = vec![twice];
    for change in [
        ("client_id", "https://localhost:1/client.json"),
        ("client_id", "helper"),
        ("redirect_uri", "https://evil.example/back"),
        ("response_type", "token"),
        ("code_challenge_method", "plain"),
        ("code_challenge", VERIFIER.get(..20).unwrap()),
        ("resource", "https://other.example/mcp"),
    ] {
        wrong.push(system.start(&[change]).into());
    }
    for address in wrong {
        let answer = system.get(&address).await;
        assert_eq!((answer.status().as_u16(), answer.headers().get("location")), (400, None), "{address}");
    }
    system.document.lock().unwrap()["client_id"] = json!("https://agents.example/client.json");
    assert_eq!(system.get(system.start(&[])).await.status(), 400, "the document is about another one");
    assert_eq!(world.hub.read(connect_requests).await, []);
}

#[tokio::test]
async fn one_that_only_registers_has_proved_nothing() {
    let mut world = World::new().await;
    let system = System::new(&mut world).await;
    let register = async |redirect: &str| {
        let about =
            json!({ "client_name": "Agents", "redirect_uris": [redirect], "logo_uri": "https://a.dev/x" });
        let request = system.http.post(format!("{}/oauth/register", system.hub)).body(about.to_string());
        let answer = request.send().await.unwrap();
        (answer.status().as_u16(), answer.json::<Value>().await.unwrap())
    };
    assert_eq!(register("http://agents.example/back").await.1["error"], "invalid_redirect_uri");
    let (status, client) = register(BACK).await;
    assert_eq!((status, &client["token_endpoint_auth_method"]), (201, &json!("none")));
    let page = system.begin(&[("client_id", client["client_id"].as_str().unwrap())]).await;
    let waiting = world.hub.read(connect_requests).await;
    assert_eq!((waiting[0].address.as_ref(), waiting[0].picture), (None, None));
    assert!(system.get(&page).await.text().await.unwrap().contains("Nobody has checked who it is"));
}

#[tokio::test]
async fn a_declined_one_goes_back_only_if_the_user_wants_that() {
    let mut world = World::new().await;
    let system = System::new(&mut world).await;
    let page = system.begin(&[]).await;
    let id = world.hub.read(connect_requests).await[0].id;
    world.run(move |tx| decline_connect(tx, User, id)).await.unwrap();
    let answer = system.get(&page).await;
    assert_eq!((answer.status().as_u16(), answer.headers().get("location")), (200, None));
    let link = format!("href=\"{BACK}?error=access_denied&amp;iss=");
    assert!(answer.text().await.unwrap().contains(&link));
}

#[tokio::test]
async fn who_has_no_access_learns_how_to_get_it() {
    let mut world = World::new().await;
    let system = System::new(&mut world).await;
    for (path, place) in [("mcp", "mcp"), ("a2a/message:send", "a2a")] {
        let refused = system.http.post(format!("{}/{path}", system.hub)).send().await.unwrap();
        let how = refused.headers()["www-authenticate"].to_str().unwrap().to_owned();
        let at = format!("{}/.well-known/oauth-protected-resource/{place}", system.hub);
        assert_eq!(
            (refused.status().as_u16(), how),
            (401, format!("Bearer resource_metadata=\"{at}\", scope=\"work\""))
        );
        let about: Value = system.get(&at).await.json().await.unwrap();
        assert_eq!(about["resource"], format!("{}/{place}", system.hub));
        assert_eq!(about["authorization_servers"], json!([system.hub]));
    }
    let request = system.http.post(format!("{}/mcp", system.hub)).bearer_auth("old").send().await.unwrap();
    assert!(request.headers()["www-authenticate"].to_str().unwrap().contains("error=\"invalid_token\""));
}

/// Others in the network could read the tokens.
#[tokio::test]
async fn nobody_signs_in_without_encryption() {
    let mut world = World::new().await;
    let system = System::new(&mut world).await;
    for path in [".well-known/oauth-authorization-server", ".well-known/oauth-protected-resource/mcp"] {
        let request = system.http.get(format!("{}/{path}", system.hub)).header("host", "hub.example");
        assert_eq!(request.send().await.unwrap().status(), 404, "{path}");
    }
    let refused = system.http.get(system.start(&[])).header("host", "hub.example").send().await.unwrap();
    assert_eq!(refused.status(), 400);
    assert_eq!(world.hub.read(connect_requests).await, []);
    let card =
        system.http.get(format!("{}/.well-known/agent-card.json", system.hub)).header("host", "hub.example");
    let card: Value = card.send().await.unwrap().json().await.unwrap();
    assert!(card["securitySchemes"].get("connect").is_none());
}

#[tokio::test]
async fn one_that_waits_too_long_is_gone_with_its_picture() {
    let mut world = World::new().await;
    let system = System::new(&mut world).await;
    let stop = CancellationToken::new();
    tokio::spawn(Box::new(ConnectService(world.hub.store.clone())).run(stop));
    system.begin(&[]).await;
    let picture = FileHash::of(PICTURE);
    assert_eq!(world.hub.read(move |connection| uses_of(connection, picture)).await.len(), 1);
    let mut events = world.hub.store.subscribe();
    world.hub.store.clock.advance(Duration::from_mins(5));
    let ended = async { while events.recv().await.unwrap().kind != "connect_request.ended" {} };
    tokio::time::timeout(Duration::from_secs(10), ended).await.unwrap();
    assert_eq!(world.hub.read(connect_requests).await, []);
    assert_eq!(world.hub.read(move |connection| uses_of(connection, picture)).await, [""; 0]);
}

#[tokio::test]
async fn an_old_refresh_token_also_ends_what_is_open() {
    let mut world = World::new().await;
    let system = System::new(&mut world).await;
    let tokens = system.signed_in(&world).await;
    let (access, refresh) =
        (tokens["access_token"].as_str().unwrap(), tokens["refresh_token"].as_str().unwrap());
    let client = Client::new(&system.hub, Some(access.to_owned()));
    let mut open = Stream::events(&client, json!({ "name": "request.finished" })).await;
    assert!(open.next().await.is_some(), "it is open");
    let renew = [("grant_type", "refresh_token"), ("refresh_token", refresh), ("client_id", &system.id)];
    assert_eq!(system.post("token", &renew).await.0, 200);
    assert_eq!(system.post("token", &renew).await.0, 400);
    open.expect_end().await;
}
