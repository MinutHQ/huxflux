//! A server in a workspace, as a phone away from home sees it: through a real relay, and a port of its own.
#![cfg(target_os = "linux")]

use std::time::{Duration, Instant};

use futures_util::future::join_all;
use huxflux_testkit::{Client, Phone, identity};
use huxflux_tunnel::{App, Link};
use huxflux_viewer::{Hub, LocalName, Shown as Viewed, Wanted};
use reqwest::Method;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional},
    net::TcpListener,
    process::Child,
    sync::watch,
    time::{sleep, timeout},
};

use crate::{
    previews::{BIG, Shown, echoes, serve, until_ended},
    remote::relay,
    support::{SOON, until},
    workbench::{Bench, bench},
};

const QUICK: Duration = Duration::from_millis(500);

struct Away {
    bench: Bench,
    app: App,
    hub: Hub,
    client: String,
    wanted: Value,
    _relay: Child,
}

impl Away {
    async fn new() -> Self {
        let (bench, (child, url)) = (bench().await, relay().await);
        bench.client.post("/v1/remote", &json!({ "relay": url })).await;
        let (app, token, client) = pair(&bench).await;
        let hub = Hub::new(app.clone(), &token.into()).unwrap();
        let wanted = serve(&bench).await;
        Self { bench, app, hub, client, wanted, _relay: child }
    }

    /// The preview, and a browser on the phone that has opened it.
    async fn show(&self) -> (Viewed, Shown) {
        self.show_server(&self.wanted).await
    }

    async fn show_server(&self, server: &Value) -> (Viewed, Shown) {
        let wanted = Wanted {
            workspace: server["workspace"].as_str().unwrap().parse().unwrap(),
            process: server["process"].as_str().unwrap().into(),
            port: server["port"].as_u64().unwrap().try_into().unwrap(),
            name: LocalName::Own,
        };
        let (viewed, link) = self.hub.show(wanted).await.unwrap();
        let browser = browser(&viewed, &link).await;
        (viewed, browser)
    }

    /// How long a small question to the hub takes at worst, out of many.
    async fn slowest_answer(&self) -> Duration {
        let mut slowest = Duration::ZERO;
        for _ in 0..40 {
            let start = Instant::now();
            self.hub.ask::<Value>(Method::GET, "/v1/agents", &Value::Null).await.unwrap();
            slowest = slowest.max(start.elapsed());
        }
        slowest
    }
}

async fn browser(viewed: &Viewed, link: &str) -> Shown {
    let preview = json!({ "id": viewed.id, "origin": viewed.origin });
    Shown::enter(&json!({ "preview": preview, "link": { "url": link } })).await
}

async fn pair(bench: &Bench) -> (App, String, String) {
    pair_with(&bench.client).await
}

pub(crate) async fn pair_with(client: &Client) -> (App, String, String) {
    until(client, "/v1/remote", |remote| remote["state"] == "connected").await;
    let link = client.post("/v1/remote/links", &Value::Null).await;
    let link: Link = link["link"].as_str().unwrap().parse().unwrap();
    let mut phone = Phone::new(&link, identity()).await;
    let id = phone.pair(&link).await;
    ((*phone.app).clone(), phone.token.clone().unwrap(), id)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_preview_works_on_a_phone_like_at_home() {
    let away = Away::new().await;
    let (viewed, shown) = away.show().await;
    assert!(viewed.origin.starts_with("http://p") && viewed.origin.contains(".localhost:"));
    let seen = shown.get("/").await.text().await.unwrap();
    assert!(!seen.to_lowercase().contains("huxflux"), "nothing of the hub: {seen}");
    assert_eq!(shown.get("/big").await.bytes().await.unwrap().len(), BIG);
    let sent = shown.post("/", vec![1; BIG / 4]).await.text().await.unwrap();
    assert_eq!(sent, (BIG / 4).to_string());

    // Each part comes when the server sends it, not at the end.
    let mut updates = shown.get("/events").await;
    for number in 0..3 {
        let part = timeout(SOON, updates.chunk()).await.unwrap().unwrap().unwrap();
        assert!(String::from_utf8_lossy(&part).contains(&format!("data: {number}")), "{part:?}");
    }
    let many = join_all((0..60).map(|_| async { shown.get("/").await.status().as_u16() })).await;
    assert!(many.iter().all(|status| *status == 200), "{many:?}");
    let mut sockets = Vec::new();
    for _ in 0..20 {
        sockets.push(shown.socket().await);
    }
    for socket in &mut sockets {
        assert!(echoes(socket).await);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_browser_with_the_link_gets_in_and_only_until_it_ends() {
    let away = Away::new().await;
    let (viewed, shown) = away.show().await;
    // Another program on the phone, and a website whose name leads to this port.
    let port = viewed.origin.rsplit_once(':').unwrap().1;
    let (at, http) =
        (format!("http://127.0.0.1:{port}/"), reqwest::Client::builder().no_proxy().build().unwrap());
    let host = viewed.origin.strip_prefix("http://").unwrap();
    let ask = async |host: &str| http.get(&at).header("host", host).send().await.unwrap().status().as_u16();
    assert_eq!(ask(host).await, 403);
    assert_eq!(ask("evil.example").await, 421);
    assert_eq!(ask(&format!("127.0.0.1:{port}")).await, 421);

    // Another app of the same user doesn't get in, not even with the preview's ID.
    let path = format!("/v1/previews/{}/connections", viewed.id);
    let (other, token, _) = pair(&away.bench).await;
    let other = Hub::new(other, &token.into()).unwrap();
    let refused = other.ask::<Value>(Method::POST, &path, &json!({})).await.unwrap_err();
    assert!(refused.to_string().contains("preview_not_found"), "{refused}");
    let refused = away.bench.client.refused(Method::POST, &path, &json!({})).await;
    assert_eq!(refused, (404, "preview_not_found".into()));
    let links = format!("/v1/previews/{}/links", viewed.id);
    let refused = away.bench.client.refused(Method::POST, &links, &json!({})).await;
    assert_eq!(refused, (404, "preview_not_found".into()));

    let new = |change: Value| {
        let mut new = away.wanted.clone();
        new["reach"] = json!("device");
        new.as_object_mut().unwrap().append(&mut change.as_object().unwrap().clone());
        new
    };
    let home = &away.bench.client;
    let nowhere = home.refused(Method::POST, "/v1/previews", &new(json!({}))).await;
    assert_eq!(nowhere.1, "no_device_port");
    let elsewhere = new(json!({ "device_port": 1, "address": "192.168.1.2" }));
    assert_eq!(home.refused(Method::POST, "/v1/previews", &elsewhere).await.1, "invalid_address");
    let own = home.post("/v1/previews", &new(json!({ "device_port": 1, "address": "127.0.0.1" }))).await;
    assert_eq!(own["preview"]["origin"], "http://127.0.0.1:1");
    let own = format!("/v1/previews/{}/connections", own["preview"]["id"].as_str().unwrap());
    assert_eq!(home.refused(Method::POST, &own, &json!({})).await.1, "needs_http2");

    let mut socket = shown.socket().await;
    assert!(echoes(&mut socket).await);
    // As after the app started anew. The preview of the other app stays.
    let (viewed, again) = away.show().await;
    assert!(!echoes(&mut socket).await);
    assert_eq!(shown.get_anew("/").await.status().as_u16(), 502);
    let list = home.get("/v1/previews").await.1;
    assert_eq!(list.as_array().unwrap().len(), 2);
    home.send(Method::DELETE, own.strip_suffix("/connections").unwrap(), &Value::Null).await;
    let shown = again;
    let mut socket = shown.socket().await;
    // Closed on another device.
    away.bench.client.send(Method::DELETE, &format!("/v1/previews/{}", viewed.id), &Value::Null).await;
    assert!(!echoes(&mut socket).await);
    let closed = shown.get_anew("/").await;
    assert_eq!(closed.status().as_u16(), 502);
    assert!(closed.text().await.unwrap().contains("This preview is closed"));

    let (_viewed, shown) = away.show().await;
    let mut socket = shown.socket().await;
    let path = format!("/v1/clients/{}", away.client);
    away.bench.client.send(Method::DELETE, &path, &Value::Null).await;
    until_ended(&mut socket).await;
    assert_eq!(shown.get_anew("/").await.status().as_u16(), 502);
    let gone = async {
        let list = async || away.bench.client.get("/v1/previews").await.1;
        while list().await != json!([]) {
            sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(SOON, gone).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_preview_holds_up_neither_the_app_nor_other_previews() {
    let away = Away::new().await;
    let (_slow, slow) = away.show().await;
    let second = serve(&away.bench).await;
    let (_other, other) = away.show_server(&second).await;
    let mut socket = slow.socket().await;
    // Loads much more than fits anywhere, and reads nothing of it.
    let mut stuck = join_all((0..5).map(|_| slow.get("/endless"))).await;
    sleep(Duration::from_secs(1)).await;
    assert!(away.slowest_answer().await < QUICK);
    // The same in the other direction.
    let uploads = join_all((0..2).map(|_| slow.try_post("/stall", vec![0; BIG / 4])));
    assert!(timeout(Duration::from_secs(1), uploads).await.is_err());
    assert_eq!(other.post("/", vec![0; 1 << 20]).await.text().await.unwrap(), "1048576");
    let mut loading = other.get("/endless").await;
    let mut read = 0;
    while read < BIG / 8 {
        read += timeout(SOON, loading.chunk()).await.unwrap().unwrap().unwrap().len();
    }
    let sent = async || slow.get("/sent").await.text().await.unwrap().parse::<usize>().unwrap();
    let before = sent().await;
    sleep(Duration::from_secs(1)).await;
    // The system's own buffers are most of it.
    assert!(before < 80_000_000 && sent().await == before, "nothing may collect what nobody reads");
    // It goes on when it is read, with more than was on its way.
    while sent().await == before {
        for _ in 0..100 {
            timeout(SOON, stuck[0].chunk()).await.unwrap().unwrap().unwrap();
        }
    }
    assert!(echoes(&mut socket).await);
}

/// A way to the relay that can be cut, as when a phone loses its network.
pub(crate) async fn cuttable(app: &mut App) -> watch::Sender<bool> {
    let relay = app.relay.socket_addrs(|| None).unwrap()[0];
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    app.relay = format!("http://{}/", listener.local_addr().unwrap()).parse().unwrap();
    let (is_up, watching) = watch::channel(true);
    tokio::spawn(async move {
        while let Ok((mut near, _)) = listener.accept().await {
            let mut watching = watching.clone();
            tokio::spawn(async move {
                if !*watching.borrow_and_update() {
                    return;
                }
                let mut far = tokio::net::TcpStream::connect(relay).await.unwrap();
                tokio::select! {
                    _ = copy_bidirectional(&mut near, &mut far) => {}
                    _ = watching.wait_for(|is_up| !is_up) => {}
                }
            });
        }
    });
    is_up
}

#[tokio::test(flavor = "multi_thread")]
async fn a_preview_goes_on_after_the_network_was_lost() {
    let mut away = Away::new().await;
    let network = cuttable(&mut away.app).await;
    let (app, token, _) = pair(&away.bench).await;
    away.app.identity = app.identity;
    away.hub = Hub::new(away.app.clone(), &token.into()).unwrap();
    let (_viewed, shown) = away.show().await;
    let mut socket = shown.socket().await;
    network.send(false).unwrap();
    assert!(!echoes(&mut socket).await);
    let lost = shown.get("/").await;
    assert_eq!(lost.status().as_u16(), 502);
    assert!(lost.text().await.unwrap().contains("http-equiv=\"refresh\""), "the page tries again");
    network.send(true).unwrap();
    let again = async {
        while shown.get("/").await.status().as_u16() != 200 {
            sleep(Duration::from_millis(50)).await;
        }
    };
    timeout(SOON, again).await.unwrap();
    let mut socket = shown.socket().await;
    assert!(echoes(&mut socket).await);
    // Without a word to the browser, the port would hold on to it.
    socket.shutdown().await.unwrap();
    assert_eq!(timeout(SOON, socket.read(&mut [0])).await.unwrap().unwrap(), 0);
}

/// `cargo nextest run --release -p huxflux-cli --run-ignored=only away::cost`
#[tokio::test(flavor = "multi_thread")]
#[ignore = "only measures"]
async fn cost() {
    let away = Away::new().await;
    let home = Shown::enter(&away.bench.client.post("/v1/previews", &away.wanted).await).await;
    let (_viewed, phone) = away.show().await;
    let mut lines =
        vec![format!("quiet: a small answer of the hub takes {:?} at worst", away.slowest_answer().await)];
    for (name, shown) in [("home", &home), ("phone", &phone)] {
        let mut times = Vec::new();
        for _ in 0..20 {
            // Like a small app in development: 40 files, six at a time.
            let start = Instant::now();
            join_all((0..6).map(|_| async {
                for _ in 0..7 {
                    shown.get("/file").await.bytes().await.unwrap();
                }
            }))
            .await;
            times.push(start.elapsed());
        }
        times.sort();
        let start = Instant::now();
        shown.get("/big").await.bytes().await.unwrap();
        lines.push(format!("{name}: a page takes {:?}, {BIG} bytes {:?}", times[10], start.elapsed()));
    }
    let loading = async { join_all((0..6).map(|_| async { phone.get("/big").await.bytes().await })).await };
    let (_, slowest) = tokio::join!(loading, away.slowest_answer());
    lines.push(format!("while six big files load: {slowest:?} at worst"));
    panic!("{}", lines.join("\n"));
}
