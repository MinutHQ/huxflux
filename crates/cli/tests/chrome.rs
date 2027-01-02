//! A worker in the user's own browser, with all the real programs. It has to be asked for by name, because not every
//! computer has Chromium: `--run-ignored only -E 'test(/^chrome::/)'`.
#![cfg(target_os = "linux")]

use std::process::Stdio;

use huxflux_testkit::{Chromium, Client, Websites};
use reqwest::Method;
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::support::{Computer, agent, machine, say, transcript, until};

/// Shows who is signed in, as websites do with what the browser kept.
const PAGE: &str = "<title>Shop</title><p id=who></p><button onclick=\"who.textContent='Bought'\">Buy</button>\
                    <script>who.textContent = localStorage.me ? 'Hello ' + localStorage.me : 'Signed out'</script>";

/// Lets the worker run these, and returns what it said since.
async fn runs(client: &Client, agent: &str, commands: &[String], end: &str) -> String {
    let lines: Vec<_> = commands.iter().map(|command| format!("shell {command}")).collect();
    say(client, agent, &format!("{}\nsay {end}", lines.join("\n"))).await;
    let done = |entries: &Value| {
        let text = entries[0]["content"]["text"].as_str().unwrap_or_default();
        entries[0]["kind"] == "text" && text.ends_with(end)
    };
    until(client, &format!("/v1/agents/{agent}/transcript"), done).await;
    let said: String = transcript(client, agent).await.into_iter().map(|(_, text)| text + "\n").collect();
    // After the message itself, which has it too.
    said.rsplit_once(&format!("say {end}")).unwrap().1.to_owned()
}

async fn connect(client: &Client, machine: &str, user_home: &TempDir) -> Chromium {
    let path = format!("/v1/machines/{machine}/chrome");
    assert_eq!(client.get(&path).await.1, json!({ "state": "not_set_up" }));
    let code = client.post(&format!("{path}/code"), &Value::Null).await;
    let extension = code["extension"].as_str().unwrap();
    let mut browser = Chromium::open(user_home.path(), extension.as_ref()).await;
    let mut events = client.follow(&format!("?topics=machine:{machine}")).await;
    browser.types_code(code["code"].as_str().unwrap()).await;
    while events.next().await.unwrap().kind != "machine.chrome_changed" {}
    assert_eq!(client.get(&path).await.1, json!({ "state": "connected" }));
    browser
}

async fn give(client: &Client, agent: &str, browser: &str) {
    let access = json!({ "runs_in": "machine", "level": "limited", "browser": browser });
    client.post("/v1/access", &json!({ "scope": agent, "access": access })).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Chromium"]
async fn a_worker_acts_as_the_user_only_where_the_user_allows_it() {
    let (computer, user_home) = (Computer::new().await, TempDir::new().unwrap());
    tokio::fs::create_dir_all(user_home.path().join(".config/chromium")).await.unwrap();
    let mut start = computer.command(&["start"]);
    let _hub = start.env("HOME", user_home.path()).stdout(Stdio::null()).spawn().unwrap();
    let client = computer.client().await;
    let machine = machine(&client).await;
    let mut browser = connect(&client, &machine, &user_home).await;
    let site = Websites::new(&[("/", PAGE)]).await;
    let (shop, other) = (site.at("good"), site.at("evil"));
    let users = browser.opens(&format!("{shop}/")).await;
    browser.runs(&users, "localStorage.me = 'Ada Lovelace'").await;

    let (worker, colleague) = (agent(&client, &machine).await, agent(&client, &machine).await);
    give(&client, &worker, "chrome").await;
    let hux = |words: &str| format!("hux browser {words}; echo code $?");
    let said = runs(&client, &worker, &[hux("help"), hux(&format!("open {shop}")), hux("look")], "one").await;
    assert!(said.contains("The user's own Chrome") && said.contains("code 3"), "{said}");
    assert!(!said.contains("Ada Lovelace"), "{said}");
    let waiting = client.get("/v1/approvals").await.1;
    assert!(waiting[0]["summary"].as_str().unwrap().contains(&shop), "{waiting}");

    let answer = format!("/v1/approvals/{}/answer", waiting[0]["id"].as_str().unwrap());
    client.post(&answer, &json!({ "answer": "approve" })).await;
    let commands = [
        hux(&format!("open {shop}")),
        hux("look"),
        hux("click $(hux browser look | grep -o 'ref=e[0-9]*' | head -1 | cut -c5-)"),
        hux("look"),
        hux("show 'The shop'"),
        hux(&format!("open {other}")),
    ];
    let said = runs(&client, &worker, &commands, "two").await;
    assert!(said.contains("Hello Ada Lovelace") && said.contains("Bought"), "{said}");
    assert!(said.contains("Published as artifact"), "{said}");
    assert_eq!(said.matches("code 3").count(), 1, "another site is asked for too: {said}");
    assert_eq!(site.heard("evil"), [""; 0]);
    assert_eq!(browser.runs(&users, "who.textContent").await, "Signed out", "the user's own tab");

    give(&client, &colleague, "none").await;
    let said = runs(&client, &colleague, &[hux("look")], "three").await;
    assert!(said.contains("code 1") && !said.contains("Shop"), "{said}");

    let sites = format!("/v1/agents/{worker}/sites");
    assert_eq!(client.get(&sites).await.1[0]["site"], *shop);
    assert_eq!(client.send(Method::DELETE, &format!("{sites}?site={shop}"), &Value::Null).await.0, 204);
    let said = runs(&client, &worker, &[hux("look")], "four").await;
    assert!(said.contains("where you may not be") && !said.contains("Bought"), "{said}");

    let chrome = format!("/v1/machines/{machine}/chrome");
    assert_eq!(client.send(Method::DELETE, &chrome, &Value::Null).await.0, 204);
    assert_eq!(client.get(&chrome).await.1, json!({ "state": "not_set_up" }));
    browser.reads("code").await;
    let mut tabs = browser.tabs().await;
    tabs.retain(|tab| tab != "about:blank");
    assert_eq!(tabs, [format!("{shop}/")], "only the user's own tab is left");
}
