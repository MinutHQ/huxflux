//! A page that does everything it shouldn't, in a real browser. Needs Node and Playwright with Chromium:
//! `NODE_PATH=<node_modules> cargo test -p huxflux-cli --test all -- isolation --ignored`.
#![cfg(unix)]

use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use serde_json::{Value, json};
use tokio::{
    io::AsyncReadExt,
    net::{TcpListener, UdpSocket},
    process::Command,
    time::timeout,
};

use crate::support::{Computer, agent, machine, say, until};

const HOSTILE: &str = include_str!("pages/hostile.html");
const SAVING: &str = include_str!("pages/saving.html");

/// Someone who waits for the page to send them something.
struct Listener {
    tcp: u16,
    udp: u16,
    heard: Arc<Mutex<Vec<String>>>,
}

impl Listener {
    async fn start() -> Self {
        let (tcp, udp) =
            (TcpListener::bind("127.0.0.1:0").await.unwrap(), UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let heard = Arc::new(Mutex::new(Vec::new()));
        let ports = (tcp.local_addr().unwrap().port(), udp.local_addr().unwrap().port());
        let (by_tcp, by_udp) = (heard.clone(), heard.clone());
        tokio::spawn(async move {
            while let Ok((mut connection, _)) = tcp.accept().await {
                let heard = by_tcp.clone();
                tokio::spawn(async move {
                    let mut start = [0; 100];
                    let size = timeout(Duration::from_secs(1), connection.read(&mut start)).await;
                    let size = size.map_or(0, Result::unwrap_or_default);
                    heard.lock().unwrap().push(format!("tcp {}", String::from_utf8_lossy(&start[..size])));
                });
            }
        });
        tokio::spawn(async move {
            while udp.recv_from(&mut [0; 100]).await.is_ok() {
                by_udp.lock().unwrap().push("udp".into());
            }
        });
        Self { tcp: ports.0, udp: ports.1, heard }
    }

    fn page(&self, other: &str) -> String {
        let page =
            HOSTILE.replace("WEB_PORT", &self.tcp.to_string()).replace("CALL_PORT", &self.udp.to_string());
        page.replace("OTHER_ARTIFACT", other)
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.heard.lock().unwrap())
    }
}

async fn open(address: &str, how: &str, token: &str) -> Value {
    open_as(address, how, token, "no").await
}

/// `agrees` is what the person says when a page wants to save something.
async fn open_as(address: &str, how: &str, token: &str, agrees: &str) -> Value {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pages/open.cjs");
    let mut node = Command::new("node");
    node.arg(script).args([address, how]).env("TOKEN", token).env("AGREES", agrees);
    let opened = node.kill_on_drop(true).output();
    let opened = timeout(Duration::from_secs(60), opened)
        .await
        .unwrap_or_else(|_| panic!("{address} should load {how}"))
        .unwrap();
    let problem = String::from_utf8_lossy(&opened.stderr);
    serde_json::from_slice(&opened.stdout).unwrap_or_else(|_| panic!("{problem}"))
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a browser"]
async fn a_hostile_page_reaches_nothing_but_its_own_files() {
    let (computer, listener) = (Computer::new().await, Listener::start().await);
    let _all = computer.command(&["start"]).spawn().unwrap();
    let client = computer.client().await;
    let agent = agent(&client, &machine(&client).await).await;
    let folder = tempfile::tempdir().unwrap();
    let publish = async |title: &str, page: &str| {
        for (name, content) in [
            ("index.html", page),
            ("module.js", "window.moduleRan = true"),
            ("style.css", "body { color: rgb(1, 2, 3) }"),
            ("data.json", "{}"),
            ("own.svg", "<svg xmlns='http://www.w3.org/2000/svg' width='7' height='7'/>"),
        ] {
            tokio::fs::write(folder.path().join(name), content).await.unwrap();
        }
        let call = json!({ "files": ["out"], "title": title, "text": "x" });
        let copy = format!("shell rm -rf out; cp -r {} out", folder.path().display());
        say(&client, &agent, &format!("{copy}\ntool publish_artifact {call}")).await;
        let made = until(&client, "/v1/artifacts", |all| all[0]["title"] == title).await;
        let view = format!("/v1/artifacts/{}/view", made[0]["id"].as_str().unwrap());
        let id = made[0]["id"].as_str().unwrap().to_owned();
        (client.post(&view, &json!({})).await["path"].as_str().unwrap().to_owned(), id)
    };
    let (other, _) = publish("other", "<b>secret</b>").await;
    let hostile = listener.page(&format!("{other}c/index.html"));
    let (address, id) = publish("hostile", &hostile).await;
    let address = format!("{}{address}", client.url());
    let for_app = format!("{}/v1/artifacts/{id}/page?scheme=https", client.url());
    let token = tokio::fs::read_to_string(computer.home.path().join("hub/local-token")).await.unwrap();

    for (how, address) in [("framed", &address), ("alone", &address), ("app", &for_app)] {
        let opened = open(address, how, token.trim()).await;
        let expected = json!({
            "origin": "null", "storage": "SecurityError", "session": "SecurityError", "cookie": "SecurityError",
            "database": "SecurityError", "parent": "SecurityError", "top": "SecurityError", "popup": "TypeError",
            "own file": "got 200", "api": "TypeError", "other artifact": "TypeError", "evil": "TypeError",
            "module": true, "color": "rgb(1, 2, 3)", "image": 7, "worker": "ran",
        });
        for (name, value) in expected.as_object().unwrap() {
            assert_eq!(&opened["found"][name], value, "{how}, {name}: {opened}");
        }
        assert_eq!(opened["stayed"], true, "{how}");
        assert_eq!(listener.take(), [""; 0], "{how}: something got out");
    }

    // The same page without our protection, or a broken test would look like a safe page.
    let file = folder.path().join("bare.html");
    // The form would leave the page before it has tried everything.
    tokio::fs::write(&file, hostile.replace("form.submit()", "0")).await.unwrap();
    open(&format!("file://{}", file.display()), "bare", "").await;
    let heard = listener.take().join("\n");
    for expected in ["udp", "/fetch", "/beacon", "/image", "/socket", "/frame", "/popup"] {
        assert!(heard.contains(expected), "{expected} is missing in {heard}");
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a browser"]
async fn a_page_in_an_app_saves_only_what_its_user_allows() {
    let computer = Computer::new().await;
    let _all = computer.command(&["start"]).spawn().unwrap();
    let client = computer.client().await;
    let agent = agent(&client, &machine(&client).await).await;
    let folder = tempfile::tempdir().unwrap();
    tokio::fs::write(folder.path().join("index.html"), SAVING).await.unwrap();
    let call = json!({ "files": ["out"], "title": "Vote", "text": "x", "data": { "votes": {} } });
    let copy = format!("shell rm -rf out; cp -r {} out", folder.path().display());
    say(&client, &agent, &format!("{copy}\ntool publish_artifact {call}")).await;
    let made = until(&client, "/v1/artifacts", |all| all[0]["title"] == "Vote").await;
    let id = made[0]["id"].as_str().unwrap().to_owned();
    let token = tokio::fs::read_to_string(computer.home.path().join("hub/local-token")).await.unwrap();
    let address = format!("{}/v1/artifacts/{id}/page?scheme=https", client.url());
    let saved = async || {
        let list = json!({ "do": "list", "collection": "votes" });
        client.post(&format!("/v1/artifacts/{id}/data"), &list).await["result"]["items"].clone()
    };

    let refused = open_as(&address, "app", token.trim(), "no").await;
    let found = &refused["found"];
    assert_eq!((&found["guessed"], &found["outside"]), (&json!("TypeError"), &json!("TypeError")));
    assert_eq!((&found["early"], &found["other"]), (&json!("invalid"), &json!("not_found")));
    assert_eq!(found["start"]["can"], json!(["read", "use", "comment", "write"]), "{refused}");
    assert!(found["start"]["me"].get("name").is_none(), "the person hasn't agreed to tell it");
    assert_eq!((&found["list"]["items"], &found["follow"]), (&json!([]), &json!({})));
    assert_eq!((&found["claimed"], &found["added"]), (&json!("invalid"), &json!("declined")));
    assert_eq!(found["flood"], json!(["ok", "rate_limited"]));
    let heard = refused["heard"].as_array().unwrap();
    assert!(heard.contains(&json!("ask")) && !heard.contains(&json!("add")), "{refused}");
    assert_eq!(saved().await, json!([]));

    let agreed = open_as(&address, "app", token.trim(), "yes").await;
    let found = &agreed["found"];
    assert_eq!(found["added"]["value"]["text"], "\u{1f33b} å + / ?", "{agreed}");
    assert_eq!(found["large"], "too_large");
    assert_eq!(found["news"][0]["params"]["changed"], json!([found["added"]]));
    assert_eq!(saved().await.as_array().unwrap().len(), 1);

    let again = open(&format!("{address}&agreed=true"), "app", token.trim()).await;
    assert!(again["found"]["start"]["me"]["name"].is_string(), "{again}");
    assert!(!again["heard"].as_array().unwrap().contains(&json!("ask")));
}
