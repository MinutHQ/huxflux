//! The official clients against a hub, with a machine that this test plays. First run `npm ci` in `examples`.

use std::{collections::BTreeSet, path::Path, process::Stdio, sync::Arc, time::Duration};

use crate::support::{User, World, form, receiver::trusting};
use axum::{Router, body::Bytes, extract::Path as Part, http::HeaderMap, routing::post};
use huxflux_access::{Rights, allow_connect, connect_requests};
use huxflux_connections::routes;
use huxflux_protocol::{
    ANSWER, GiveAnswer, Outcome, PREPARE_WORKSPACE, PrepareWorkspace, RunnerCommand, START_TURN, STOP_TURN,
    StartTurn, StopTurn, TurnStarted, WorkspacePrepared,
};
use huxflux_remote::{Admitted, OutsideState, Remote, outside, set_outside, use_relay};
use huxflux_store::Tx;
use huxflux_testkit::{SecurePort, WebAddresses, identity};
use huxflux_web::Web;
use serde::de::DeserializeOwned;
use serde_json::json;
use tempfile::NamedTempFile;
use tokio::{net::TcpListener, process::Command};

fn read<T: DeserializeOwned>(command: RunnerCommand) -> T {
    serde_json::from_value(command.data).unwrap()
}

/// Does everything at once, except work that should wait or ask.
async fn play(mut world: World) {
    loop {
        let command = world.runner.next().await;
        let id = command.id;
        match command.kind.as_str() {
            PREPARE_WORKSPACE => {
                read::<PrepareWorkspace>(command);
                world.runner.done(id, &WorkspacePrepared { folder: "/w".into() }).await;
            }
            START_TURN => {
                let start: StartTurn = read(command);
                world.runner.done(id, &TurnStarted { session: Some("one".into()) }).await;
                let text = start.message.text;
                match text.lines().last().unwrap().trim_start_matches("> ") {
                    "wait" => {}
                    "ask" => drop(world.asks(start.turn, form("Which one?")).await),
                    text => world.finish(start.turn, &format!("Done: {text}")).await,
                }
            }
            ANSWER => {
                let given: GiveAnswer = read(command);
                assert_eq!(given.answer["content"]["name"], "blue");
                world.finish(given.turn, "Done: ask").await;
            }
            STOP_TURN => {
                let stop: StopTurn = read(command);
                world.runner.done(id, &()).await;
                world.end(stop.turn, Outcome::Stopped).await;
            }
            other => panic!("{other}"),
        }
    }
}

const CONNECT: &str = "connect.check.ts";

/// How a program reaches the hub.
enum Way {
    Near,
    /// Through a relay, at the hub's web address.
    Far,
}

/// Lets a program find the names at the relay of this test, as if DNS said so.
const FIND: &str = "data:text/javascript,import dns from 'node:dns';\
    dns.lookup = (_, options, answer) => typeof options === 'object' %26%26 options.all \
    ? answer(null, [{ address: '127.0.0.1', family: 4 }]) : answer(null, '127.0.0.1', 4);";

/// Serves the hub through the relay, and returns its address there.
async fn web_address(world: &World, places: &WebAddresses) -> String {
    let (relay, issuer) = (places.relay.clone(), places.issuer.directory.clone());
    let turn_on = move |tx: &mut Tx<'_>| {
        use_relay(tx, User, Some(&relay))?;
        set_outside(tx, User, true, Some(&issuer))
    };
    world.run(turn_on).await.unwrap();
    let (remote, web) = (Remote::new(identity(), Arc::default()), Web::new(world.hub.store.clone()));
    let api = routes(&web, &world.hub.files, world.outbound.clone()).with_state(web.clone());
    let admitted = Admitted { machines: |_| Ok(vec![]), topic: "none" };
    tokio::spawn(huxflux_remote::serve(web, remote.clone(), api, admitted, Arc::new(())));
    let open = async {
        loop {
            let remote = remote.clone();
            let now = world.hub.read(move |connection| outside(connection, &remote, 0)).await;
            match (now.state, now.address) {
                (OutsideState::Open, Some(address)) => return address,
                _ => tokio::time::sleep(Duration::from_millis(5)).await,
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(20), open).await.unwrap()
}

/// What an HTTPS proxy in front of a program does.
async fn stand_in_front(front: SecurePort, port: u16) {
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let pass_on = async move |headers: HeaderMap, body: Bytes| {
        let call = http.post(format!("http://127.0.0.1:{port}/told")).headers(headers).body(body);
        call.send().await.unwrap().status()
    };
    axum::serve(front, post(pass_on).into_make_service()).await.unwrap();
}

/// Below the ports that the system hands out by itself, or something else could get it before the program starts.
async fn port_for_a_program() -> u16 {
    let first = u16::try_from(std::process::id() % 10_000).unwrap();
    for port in (0..10_000).map(|step| 20_000 + (first + step) % 10_000) {
        if TcpListener::bind(("127.0.0.1", port)).await.is_ok() {
            return port;
        }
    }
    panic!("no port is free");
}

/// A document of a system that wants to connect, at an address that the hub trusts here.
async fn serve_document(front: SecurePort, id: String) {
    let document = json!({
        "client_id": id, "client_name": "Agents", "redirect_uris": ["http://127.0.0.1/back"],
        "token_endpoint_auth_method": "none",
    });
    let document = document.to_string();
    axum::serve(front, Router::new().fallback(async move || document)).await.unwrap();
}

/// A user who types the code that a page shows into their app. Returns the address for that.
async fn user(world: &World) -> String {
    let (store, rights) = (world.hub.store.clone(), crate::support::rights(world.machine));
    let allow = async move |Part(code): Part<String>| {
        let allow = store.write(move |tx| {
            let id = connect_requests(tx.connection())?.pop().unwrap().id;
            allow_connect(tx, User, id, &code, ("Agents", None, rights)).map(drop)
        });
        allow.await.unwrap();
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, Router::new().route("/{code}", post(allow))).await });
    address
}

async fn run(program: &str) {
    run_with(program, "hello").await;
}

async fn run_with(program: &str, text: &str) {
    for way in [Way::Near, Way::Far] {
        run_from(program, text, way).await;
    }
}

async fn run_from(program: &str, text: &str, way: Way) {
    let mut world = World::new().await;
    let port = port_for_a_program().await;
    let callback = format!("http://127.0.0.1:{port}/told");
    let front = SecurePort::open().await;
    let webhook = format!("https://localhost:{}/told", front.port());
    let document = format!("https://localhost:{}/client.json", front.port());
    world.outbound = trusting(&front);
    if program == CONNECT {
        tokio::spawn(serve_document(front, document.clone()));
    } else {
        tokio::spawn(stand_in_front(front, port));
    }
    let user = user(&world).await;
    let callbacks = BTreeSet::from([callback.parse().unwrap(), webhook.parse().unwrap()]);
    let usual = crate::support::rights(world.machine);
    world.allow(Rights { workers: 10, tokens: 1_000_000, callbacks, ..usual }).await;
    world.follow_along();
    let (key, places) = (world.key.clone(), WebAddresses::start().await);
    let url = match way {
        Way::Near => world.address().await,
        Way::Far => web_address(&world, &places).await,
    };
    let trusted = NamedTempFile::new().unwrap();
    tokio::fs::write(trusted.path(), &places.issuer.certificate).await.unwrap();
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut node = Command::new("node");
    node.args(["--import", FIND]).env("NODE_EXTRA_CA_CERTS", trusted.path());
    node.args([program, text]).current_dir(folder).env("HUXFLUX_URL", url).env("HUXFLUX_KEY", key);
    node.env("HUXFLUX_CALLBACK", callback).env("HUXFLUX_WEBHOOK", webhook).env("PORT", port.to_string());
    node.env("HUXFLUX_DOCUMENT", document).env("HUXFLUX_USER", user);
    let node = node.env("NO_PROXY", "127.0.0.1").stdin(Stdio::null()).kill_on_drop(true).output();
    let output = tokio::select! {
        output = node => output.unwrap(),
        () = play(world) => panic!("the machine stopped"),
    };
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{said}\n{}", String::from_utf8_lossy(&output.stderr));
}

#[tokio::test]
#[ignore = "needs the clients from npm"]
async fn the_official_clients_of_mcp_work() {
    run("mcp.check.ts").await;
}

#[tokio::test]
#[ignore = "needs the clients from npm"]
async fn the_example_for_mcp_works() {
    run("mcp.ts").await;
}

#[tokio::test]
#[ignore = "needs the clients from npm"]
async fn the_example_for_webhooks_works() {
    run_with("events.ts", "ask").await;
}

#[tokio::test]
#[ignore = "needs the clients from npm"]
async fn the_official_client_of_a2a_works() {
    run("a2a.check.ts").await;
}

#[tokio::test]
#[ignore = "needs the clients from npm"]
async fn the_example_for_a2a_works() {
    run("a2a.ts").await;
}

#[tokio::test]
#[ignore = "needs the clients from npm"]
async fn official_and_ordinary_clients_can_sign_in() {
    run(CONNECT).await;
}
