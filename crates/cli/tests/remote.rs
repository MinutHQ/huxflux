use std::{
    path::Path,
    process::{Output, Stdio},
};

use huxflux_kernel::FileHash;
use huxflux_relay::{Clock, Limits, Relay, SignIn, SignInSettings, routes};
use huxflux_testkit::{Browser, IdentityProvider, Phone, RELAY_ID, RELAY_SECRET, WebAddresses, identity};
use huxflux_tunnel::Link;
use reqwest::Method;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    net::TcpListener,
    process::{Child, Command},
    time::timeout,
};

use crate::support::{Computer, SOON, agent, machine, say, until};

fn text(output: Output) -> String {
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hub_without_a_screen_shows_a_qr_code_for_apps() {
    let computer = Computer::new().await;
    let _hub = computer.start(&["hub"]).await;
    let client = computer.client().await;
    let early = computer.command(&["remote"]).output().await.unwrap();
    assert!(!early.status.success());
    assert!(String::from_utf8(early.stderr).unwrap().contains("Choose a relay first"));

    // Nothing listens there, and the hub keeps trying.
    text(computer.command(&["remote", "http://127.0.0.1:1"]).output().await.unwrap());
    assert_eq!(client.get("/v1/remote").await.1["relay"], "http://127.0.0.1:1/");
    let shown = text(computer.command(&["remote"]).output().await.unwrap());
    let last = shown.lines().last().unwrap();
    assert!(last.starts_with("huxflux://pair?relay=") && shown.lines().count() > 20, "{shown}");
    let page = ["remote", "--page", "https://app.example/start"];
    let shown = text(computer.command(&page).output().await.unwrap());
    assert!(shown.lines().last().unwrap().starts_with("https://app.example/start#huxflux://pair?relay="));
    let open = computer.command(&["remote", "--page", "http://app.example"]).output().await.unwrap();
    assert!(!open.status.success(), "anyone on the way could change that page");
    text(computer.command(&["remote", "off"]).output().await.unwrap());
    assert_eq!(client.get("/v1/remote").await.1["state"], "off");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_web_address_for_agents_outside_is_turned_on_and_shown() {
    let (computer, places) = (Computer::new().await, WebAddresses::start().await);
    let _hub = computer.start(&["hub"]).await;
    text(computer.command(&["remote", &places.relay]).output().await.unwrap());
    let on = ["remote", "--outside", "on", "--issuer", &places.issuer.directory];
    let shown = text(computer.command(&on).output().await.unwrap());
    let outside = computer.client().await.get("/v1/remote").await.1["outside"].take();
    assert!(shown.contains(&format!("{}/mcp", outside["address"].as_str().unwrap())), "{shown}");
    text(computer.command(&["remote", "--outside", "off"]).output().await.unwrap());
    assert_eq!(computer.client().await.get("/v1/remote").await.1["outside"]["state"], "off");
}

/// A relay for `alice@example.com`, with its address. It needs the others for as long as it is asked.
pub(crate) async fn relay_with_sign_in() -> ((IdentityProvider, tempfile::TempDir), String) {
    let (provider, folder) = (IdentityProvider::start().await, tempfile::TempDir::new().unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let settings = SignInSettings {
        url: url.parse().unwrap(),
        issuer: provider.issuer.clone(),
        client_id: RELAY_ID.into(),
        client_secret: RELAY_SECRET.into(),
        users: "example.com".parse().unwrap(),
        file: folder.path().join("relay.db"),
        clock: Clock::default(),
    };
    let relay = Relay::with_sign_in(Limits::default(), SignIn::open(settings).await.unwrap());
    tokio::spawn(async move { axum::serve(listener, routes(relay)).await });
    ((provider, folder), url)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_relay_that_asks_who_somebody_is_gets_an_answer_from_a_browser() {
    let (_kept, url) = relay_with_sign_in().await;
    let computer = Computer::new().await;
    let _hub = computer.start(&["hub"]).await;
    computer.client().await;
    let mut asking = computer.command(&["remote", &url]).stdout(Stdio::piped()).spawn().unwrap();
    let mut lines = BufReader::new(asking.stdout.take().unwrap()).lines();
    let address = async {
        loop {
            let line = lines.next_line().await.unwrap().unwrap();
            if line.starts_with(&url) {
                return line;
            }
        }
    };
    let address = timeout(SOON, address).await.unwrap();
    assert_eq!(Browser::default().sign_in(&address).await.status, 200);
    let done = timeout(SOON, lines.next_line()).await.unwrap().unwrap().unwrap();
    assert!(done.starts_with("Connected as alice@example.com."), "{done}");
    assert!(asking.wait().await.unwrap().success());
    let again = text(computer.command(&["remote", &url]).output().await.unwrap());
    assert!(again.starts_with("Connected as"), "{again}");
}

/// The program that a host runs, with its address.
pub(crate) async fn relay() -> (Child, String) {
    let program = Path::new(env!("CARGO_BIN_EXE_huxflux")).with_file_name("huxflux-relay");
    assert!(program.exists(), "build it first with `cargo build -p huxflux-relay`");
    let mut command = Command::new(program);
    command
        .args(["--hubs", "any"])
        .env_clear()
        .env("HUXFLUX_RELAY_LISTEN", "127.0.0.1:0")
        .env("NO_COLOR", "1");
    let mut relay = command.stderr(Stdio::piped()).kill_on_drop(true).spawn().unwrap();
    let mut lines = BufReader::new(relay.stderr.take().unwrap()).lines();
    let ready = async {
        loop {
            let line = lines.next_line().await.unwrap().expect("the relay should start");
            if let Some((_, address)) = line.split_once("listening on ") {
                return format!("http://{address}/");
            }
        }
    };
    let url = timeout(SOON, ready).await.unwrap();
    tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
    (relay, url)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_gets_a_whole_artifact_through_the_relay() {
    let ((_relay, url), computer) = (relay().await, Computer::new().await);
    let _all = computer.command(&["start"]).spawn().unwrap();
    let client = computer.client().await;
    let agent = agent(&client, &machine(&client).await).await;
    let script = "shell mkdir -p out/a && echo '<script src=\"a/b c.js\"></script>' > out/index.html && \
                head -c 3000000 /dev/zero > 'out/a/b c.js'";
    let publish = r#"tool publish_artifact {"files":["out"],"title":"Sales","text":"Sales per region"}"#;
    say(&client, &agent, &format!("{script}\n{publish}")).await;
    let made = until(&client, "/v1/artifacts", |all| all[0]["title"] == "Sales").await;

    text(computer.command(&["remote", &url]).output().await.unwrap());
    until(&client, "/v1/remote", |remote| remote["state"] == "connected").await;
    let link = client.post("/v1/remote/links", &Value::Null).await;
    let link: Link = link["link"].as_str().unwrap().parse().unwrap();
    let mut phone = Phone::new(&link, identity()).await;
    phone.pair(&link).await;

    let phone = phone.client();
    let path = format!("/v1/artifacts/{}/page?scheme=own", made[0]["id"].as_str().unwrap());
    let page: Value = phone.request(Method::GET, &path).send().await.unwrap().json().await.unwrap();
    assert!(page["html"].as_str().unwrap().contains("src=\"c/index.html\""), "{page}");
    let policy = page["file_headers"]["content-security-policy"].as_str().unwrap();
    assert!(policy.contains(page["folder"].as_str().unwrap()), "{policy}");
    let files = page["files"].as_array().unwrap();
    let paths: Vec<_> = files.iter().map(|file| file["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["a/b c.js", "index.html"]);
    for file in files {
        let hash = file["hash"].as_str().unwrap();
        let content = phone.request(Method::GET, &format!("/v1/files/{hash}")).send().await.unwrap();
        let content = content.bytes().await.unwrap();
        assert_eq!(FileHash::of(&content).to_string(), hash);
        assert_eq!(file["size"], json!(content.len()));
    }
}
