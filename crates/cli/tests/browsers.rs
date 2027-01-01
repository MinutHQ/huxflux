//! A real browser that looks at what a worker with limits runs, with all the real programs. It has to be asked for by
//! name, because not every computer has a browser: `--run-ignored only -E 'test(/^browsers::/)'`.
#![cfg(target_os = "linux")]

use std::{process::Stdio, time::Duration};

use huxflux_relay::{Limits, Relay, routes};
use huxflux_testkit::{Client, Phone, identity};
use reqwest::Method;
use serde_json::{Value, json};
use tokio::{
    fs,
    net::TcpListener,
    process::Command,
    time::{sleep, timeout},
};

use crate::{
    localhost::Elsewhere,
    support::{Computer, SOON, agent, machine, say, transcript, until},
};

/// The worker's own address is the only one that a page finds on `localhost`.
const SCRIPT: &str = r#"shell mkdir site; echo '<title>Mine</title><button onclick="this.after(`Pressed`)">Press</button>' > site/index.html
shell (cd site && setsid python3 -m http.server 3000 >/dev/null 2>&1 &) ; until curl -s localhost:3000 >/dev/null; do sleep 0.05; done
shell hux browser open localhost:3000
shell hux browser click $(hux browser look | grep -o 'ref=e[0-9]*' | head -1 | cut -c5-)
shell hux browser look
shell file=$(hux browser screenshot | cut -d' ' -f3); head -c 4 $file | tail -c 3
shell hux browser open http://HUB/v1/health
shell hux browser look
shell ps -e | grep -c chrome
say the end"#;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a browser"]
async fn a_worker_tests_what_it_runs() {
    let computer = Computer::new().await;
    let _hub = computer.command(&["start"]).stdout(Stdio::null()).spawn().unwrap();
    let client = computer.client().await;
    let machine = machine(&client).await;
    let access = json!({ "runs_in": "machine", "level": "limited", "browser": "own" });
    client.post("/v1/access", &json!({ "scope": "default", "access": access })).await;
    let agent = agent(&client, &machine).await;
    say(&client, &agent, &SCRIPT.replace("HUB", &computer.address.to_string())).await;
    let said = said_until(&client, &agent, "the end").await;
    let said = said.split_once("say the end").unwrap().1;
    assert!(said.contains("Mine") && said.contains("Pressed"), "{said}");
    assert!(said.contains("PNG"), "a picture that the worker can read: {said}");
    assert!(said.contains("has no program that answers") && !said.contains("\"version\""), "{said}");
    assert!(said.contains("0\n[1]"), "the browser runs somewhere else: {said}");
}

/// Reports every key, as a page that sends them to its server would.
const SIGN_IN: &str = r#"shell mkdir site; echo '<title>Mine</title><body style="margin:0"><input type=password aria-label=Secret style="position:absolute;left:0;top:0;width:300px;height:50px" oninput="document.title=`Has ${this.value.length}`;fetch(`/typed`)"><button>Send</button>' > site/index.html
shell (cd site && setsid python3 -m http.server 3000 >/dev/null 2>&1 &) ; until curl -s localhost:3000 >/dev/null; do sleep 0.05; done
shell hux browser open localhost:3000
say the end"#;

/// Everything that was said until the worker says `last`.
async fn said_until(client: &Client, agent: &str, last: &str) -> String {
    let done = |entries: &Value| {
        let text = entries[0]["content"]["text"].as_str().unwrap_or_default();
        entries[0]["kind"] == "text" && text.ends_with(last)
    };
    until(client, &format!("/v1/agents/{agent}/transcript"), done).await;
    transcript(client, agent).await.into_iter().map(|(_, text)| text + "\n").collect()
}

/// Asks as an app does, until something fits.
async fn watch(client: &Client, browser: &str, fits: impl Fn(&Value) -> bool) -> Value {
    let ask = async |path: &str| {
        let (status, seen) = client.send(Method::GET, path, &Value::Null).await;
        assert_eq!(status, 200, "{seen}");
        seen
    };
    let looking = async {
        let mut seen = ask(browser).await;
        while !fits(&seen) {
            seen = ask(&format!("{browser}?after={}", seen["number"])).await;
        }
        seen
    };
    timeout(SOON, looking).await.unwrap()
}

/// Every file below, except the programs of others.
async fn files_with(folder: &std::path::Path, secret: &str) -> Vec<String> {
    let (mut folders, mut found) = (vec![folder.to_owned()], Vec::new());
    while let Some(folder) = folders.pop() {
        let mut entries = fs::read_dir(folder).await.unwrap();
        while let Some(entry) = entries.next_entry().await.unwrap() {
            let kind = entry.file_type().await.unwrap();
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_file() {
                let content = fs::read(entry.path()).await.unwrap();
                if content.windows(secret.len()).any(|part| part == secret.as_bytes()) {
                    found.push(entry.path().display().to_string());
                }
            }
        }
    }
    found
}

/// The same hub through a relay, encrypted.
async fn from_a_phone(client: &Client) -> Phone {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, routes(Relay::new(Limits::default()))).await });
    client.post("/v1/remote", &json!({ "relay": relay })).await;
    until(client, "/v1/remote", |remote| remote["state"] == "connected").await;
    let link = client.post("/v1/remote/links", &Value::Null).await["link"].as_str().unwrap().parse().unwrap();
    let mut phone = Phone::new(&link, identity()).await;
    phone.pair(&link).await;
    phone
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a browser"]
async fn the_user_takes_over_from_a_phone_and_what_they_type_is_kept_nowhere() {
    let computer = Computer::new().await;
    let log = computer.home.path().join("everything.log");
    let start = |kind: &str| {
        let file = std::fs::OpenOptions::new().create(true).append(true).open(&log).unwrap();
        // The most that anyone can ask for.
        let mut command = computer.command(&[kind, "--log", "trace"]);
        command.stdout(Stdio::null()).stderr(file).spawn().unwrap()
    };
    let (_hub, client) = (start("hub"), computer.client().await);
    let mut runner = start("runner");
    let machine = machine(&client).await;
    let access = json!({ "runs_in": "machine", "level": "limited", "browser": "own" });
    client.post("/v1/access", &json!({ "scope": "default", "access": access })).await;
    let agent = agent(&client, &machine).await;
    say(&client, &agent, SIGN_IN).await;
    said_until(&client, &agent, "the end").await;

    let workspace = client.get("/v1/workspaces").await.1[0]["id"].as_str().unwrap().to_owned();
    let browser = format!("/v1/workspaces/{workspace}/browser");
    let phone = from_a_phone(&client).await;
    let phone_client = phone.client();
    let seen = watch(&phone_client, &browser, |seen| seen["picture"].is_object()).await;
    assert_eq!((&seen["state"], &seen["control"]), (&json!("running"), &json!("agent")), "{seen}");
    let stranger = Client::new(client.url(), None);
    assert_eq!(stranger.refused(Method::GET, &browser, &Value::Null).await.0, 401);
    let input = format!("{browser}/input");
    let typed = json!({ "inputs": [
        { "type": "press", "x": 100, "y": 20 }, { "type": "release", "x": 100, "y": 20 },
        { "type": "text", "text": "correct-horse" },
        { "type": "key_down", "key": "Z" }, { "type": "key_up", "key": "Z" },
    ] });
    let refused = phone_client.refused(Method::POST, &input, &typed).await;
    assert_eq!(refused, (409, "not_in_control".into()));
    let alone = json!({ "inputs": [{ "type": "back" }, { "type": "text", "text": "x" }] });
    let refused = phone_client.refused(Method::POST, &input, &alone).await;
    assert_eq!(refused, (400, "invalid_input".into()));
    let control = format!("{browser}/control");
    phone_client.send(Method::POST, &control, &Value::Null).await;
    watch(&client, &browser, |seen| seen["control"] == "another_client").await;
    let (status, reply) = phone_client.send(Method::POST, &input, &typed).await;
    assert_eq!(status, 204, "{reply}");
    let elsewhere =
        json!({ "inputs": [{ "type": "open", "address": "http://localhost:3000/#battery-staple" }] });
    assert_eq!(phone_client.send(Method::POST, &input, &elsewhere).await.0, 204);
    let at =
        |seen: &Value| seen["address"].as_str().is_some_and(|address| address.ends_with("battery-staple"));
    watch(&phone_client, &browser, at).await;

    say(&client, &agent, "shell hux browser look\nshell hux browser errors\nsay all done").await;
    phone_client.send(Method::DELETE, &control, &Value::Null).await;
    let said = said_until(&client, &agent, "all done").await;
    assert!(said.contains("The user had control") && said.contains("Secret"), "{said}");

    runner.kill().await.unwrap();
    let lost = watch(&client, &browser, |seen| seen["state"] == "unreachable").await;
    assert!(lost["reason"].is_string() && lost["picture"].is_null(), "{lost}");
    assert!(!said.contains("correct-horse"), "{said}");
    let log_text = fs::read_to_string(&log).await.unwrap();
    assert!(log_text.contains("TRACE"), "this would prove nothing");
    assert_eq!(files_with(computer.home.path(), "correct-horse").await, Vec::<String>::new());
    // The browser has a history of its own, in a folder that goes with it.
    let own = |file: &String| file.contains("/runner/restricted/");
    let found = files_with(computer.home.path(), "battery-staple").await;
    assert!(found.iter().all(own), "{found:?}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a browser"]
async fn a_picture_of_the_page_counts_for_a_task() {
    let computer = Computer::with("reads-prose").await;
    let _hub = computer.command(&["start"]).stdout(Stdio::null()).spawn().unwrap();
    let client = computer.client().await;
    let machine = machine(&client).await;
    let access = json!({ "runs_in": "machine", "level": "limited", "browser": "own" });
    client.post("/v1/access", &json!({ "scope": "default", "access": access })).await;
    let page = SIGN_IN.replace(
        "say the end",
        "shell hux browser show 'The form'\nshell ls -a | tail -n +3 | xargs echo In here:",
    );
    let gate = json!({ "kind": "artifact", "name": "demo", "artifact_kind": "image" });
    let finished = r#"tool save_task {"state":"finished"}"#;
    let new = json!({ "title": "Show it", "text": format!("{page}\n{finished}"), "gates": [gate] });
    let task = client.post("/v1/tasks", &new).await["id"].as_str().unwrap().to_owned();
    let to = json!({ "to": "new", "harness": "fake", "machine": machine });
    let agent = client.post(&format!("/v1/tasks/{task}/assign"), &to).await["id"].clone();
    let task = until(&client, &format!("/v1/tasks/{task}"), |task| task["state"] == "done").await;
    let said = transcript(&client, agent.as_str().unwrap()).await;
    let [shown] = task["check"]["artifacts"].as_array().unwrap().as_slice() else {
        panic!("{task} {said:?}")
    };
    assert_eq!((&shown["title"], &shown["artifact_kind"]), (&json!("The form"), &json!("image")));
    assert!(said.iter().any(|(_, text)| text.contains("Published as artifact 1")), "{said:?}");
    assert!(said.iter().any(|(_, text)| text.contains("In here: site\n")), "no new file: {said:?}");
}

/// Cookies, a redirect and a strict list for CORS, as the user's own browser sees them on another computer.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a browser"]
async fn a_website_with_an_api_works_in_the_users_browser() {
    let place = Elsewhere::new().await;
    let (_used, _) = place.both().await;
    let profile = tempfile::TempDir::new().unwrap();
    let mut chrome = Command::new("google-chrome-stable");
    chrome.args(["--headless=new", "--no-sandbox", "--disable-gpu", "--no-first-run", "--no-proxy-server"]);
    chrome.arg(format!("--user-data-dir={}", profile.path().display())).arg("--remote-debugging-port=0");
    chrome.arg(format!("http://localhost:{}/", place.site)).stdout(Stdio::null()).stderr(Stdio::null());
    let _chrome = chrome.kill_on_drop(true).spawn().unwrap();
    let said = async {
        loop {
            match fs::read_to_string(place.folder.join("said")).await {
                Ok(said) if !said.is_empty() => return said,
                _ => sleep(Duration::from_millis(20)).await,
            }
        }
    };
    let said = timeout(SOON, said).await.unwrap();
    let (site, api) = (place.site, place.api);
    let expected = format!("http://localhost:{site} http://localhost:{api}/welcome welcome known event0");
    assert_eq!(said, expected);
}
