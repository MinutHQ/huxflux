use std::process::{Output, Stdio};

use huxflux_relay::{Clock, Limits, Relay, SignIn, SignInSettings, routes};
use huxflux_testkit::{Browser, IdentityProvider, RELAY_ID, RELAY_SECRET};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    net::TcpListener,
    time::timeout,
};

use crate::support::{Computer, SOON};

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
async fn a_relay_that_asks_who_somebody_is_gets_an_answer_from_a_browser() {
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
