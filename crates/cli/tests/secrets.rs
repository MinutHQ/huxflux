//! An agent asks for something secret, and the user gives it, with the real programs.
#![cfg(target_os = "linux")]

use std::path::Path;

use huxflux_testkit::{Client, Service};
use serde_json::{Value, json};
use tokio::process::Command;

use crate::support::{Computer, SOON, agent, ended, machine, say, signal, transcript, until};

async fn until_said(client: &Client, agent: &str, text: &str) {
    let path = format!("/v1/agents/{agent}/transcript?limit=200");
    until(client, &path, |entries| entries.to_string().contains(text)).await;
}

async fn files_with(home: &Path, text: &str) -> String {
    let found = Command::new("grep").args(["-rl", text]).arg(home).output().await.unwrap();
    String::from_utf8(found.stdout).unwrap()
}

async fn limit(client: &Client) {
    client.post("/v1/access", &json!({ "scope": "default", "access": null })).await;
    let known = |machines: &Value| machines[0]["isolation"].as_array().is_some_and(|ways| !ways.is_empty());
    let machines = until(client, "/v1/machines", known).await;
    let ways = machines[0]["isolation"].as_array().unwrap();
    let way = ways.iter().find(|way| way["isolation"] == "restricted").unwrap();
    assert_eq!(way["problem"], json!(null), "the limits can't be tested here, which is not a pass");
}

async fn until_heard(service: &Service, wanted: impl Fn(&[String]) -> bool) {
    let waiting = async {
        while !wanted(&service.heard()) {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(SOON, waiting).await.expect("the service should be asked");
}

/// Everything an app can read, for one that looks for something that must not be there.
async fn everything(client: &Client, agent: &str) -> String {
    let mut all = String::new();
    for path in [
        "secret-requests",
        "credentials",
        "profiles",
        "needs-you",
        "agents",
        "machines",
        "tasks",
        "projects",
        "approvals",
    ] {
        all += &client.get(&format!("/v1/{path}")).await.1.to_string();
    }
    for path in ["", "/access", "/transcript?limit=200"] {
        all += &client.get(&format!("/v1/agents/{agent}{path}")).await.1.to_string();
    }
    all
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_gets_what_it_asks_for_and_never_sees_it() {
    let service = Service::start().await;
    let computer = Computer::new().await;
    let home = computer.home.path();
    let hub = computer.start(&["hub"]).await;
    let client = computer.client().await;
    let trusted = home.join("trusted.pem");
    tokio::fs::write(&trusted, &service.certificate).await.unwrap();
    let _runner = computer.command(&["runner"]).env("SSL_CERT_FILE", trusted).spawn().unwrap();
    let agent = agent(&client, &machine(&client).await).await;
    limit(&client).await;

    let (host, planted) = (service.host(), service.token.as_str());
    let wanted = json!({ "what": "Deploy token", "why": "To deploy the app", "hosts": [host] });
    say(&client, &agent, &format!("tool ask_for_secret {wanted}\nsay asked")).await;
    until_said(&client, &agent, "The user has been asked").await;

    // It waits also while nothing runs.
    signal(hub.id().unwrap(), "TERM").await;
    ended(hub).await;
    let _hub = computer.start(&["hub"]).await;
    let open = until(&client, "/v1/secret-requests", |open| open[0]["id"].is_string()).await;
    assert_eq!((&open[0]["why"], &open[0]["can_hide"]), (&json!("To deploy the app"), &json!(true)));
    let needs = client.get("/v1/needs-you").await.1.to_string();
    assert!(needs.contains(r#""kind":"secret""#), "{needs}");

    let credential =
        json!({ "name": "Deploy token", "hosts": [host], "sent_as": "bearer", "secret": planted });
    let answer = format!("/v1/secret-requests/{}/answer", open[0]["id"].as_str().unwrap());
    client.post(&answer, &json!({ "answer": "give", "credential": credential, "to": "worker" })).await;
    until_said(&client, &agent, "It's added to your encrypted requests").await;
    say(
        &client,
        &agent,
        &format!("shell curl --silent --noproxy '' https://{host}/work\nshell env\nsay done"),
    )
    .await;
    until_said(&client, &agent, "reached\\n[0]").await;
    assert!(service.heard()[0].contains(planted));

    // It is gone while the same program goes on, also in what it started.
    let known = client.get("/v1/credentials").await.1;
    assert_eq!(known[0]["given_to"], json!([agent]));
    assert!(known[0]["last_turn_at_ms"].is_i64(), "{known}");
    let again =
        format!("shell while true; do curl --silent --noproxy '' https://{host}/again; sleep 0.05; done");
    say(&client, &agent, &again).await;
    until_heard(&service, |heard| heard.len() > 2).await;
    assert!(service.heard().iter().all(|request| request.contains(planted)));
    let path = format!("/v1/credentials/{}", known[0]["id"].as_str().unwrap());
    let (status, _) = client.send(reqwest::Method::DELETE, &path, &Value::Null).await;
    assert_eq!(status, 204);
    until_heard(&service, |heard| !heard.last().unwrap().contains(planted)).await;
    client.post(&format!("/v1/agents/{agent}/stop"), &json!({})).await;

    let mut follower = client.follow("?after=0").await;
    let mut events = String::new();
    while !events.contains("reached") {
        let frame = follower.next().await.unwrap();
        events.extend([frame.kind, frame.data.to_string()]);
    }
    assert!(events.contains("secret.answered"), "the search looks at something: {events}");
    let all = everything(&client, &agent).await + &events;
    assert!(all.contains("Deploy token"), "the search looks at something: {all}");
    assert!(!all.contains(planted), "{all}");
    assert_eq!(files_with(home, planted).await, "", "nothing is saved as it is, also in logs");
    assert_ne!(files_with(home, "Deploy token").await, "", "the search finds what is there");
    let processes = Command::new("pgrep").args(["-f", planted]).output().await.unwrap();
    assert_eq!(processes.status.code(), Some(1));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_reads_a_secret_from_its_variable() {
    let computer = Computer::new().await;
    let _hub = computer.start(&["hub"]).await;
    let client = computer.client().await;
    let _runner = computer.start(&["runner"]).await;
    let agent = agent(&client, &machine(&client).await).await;
    let wanted = json!({ "what": "Database", "why": "To run the tests", "variable": "DB_PASSWORD" });
    say(&client, &agent, &format!("tool ask_for_secret {wanted}\nsay asked")).await;
    let open = until(&client, "/v1/secret-requests", |open| open[0]["id"].is_string()).await;
    assert_eq!(open[0]["can_hide"], false, "it has no limits here");
    let sent_as = json!({ "variable": { "name": "DB_PASSWORD" } });
    let credential = json!({ "name": "Database", "hosts": [], "sent_as": sent_as, "secret": "pl4nted" });
    let answer = format!("/v1/secret-requests/{}/answer", open[0]["id"].as_str().unwrap());
    client.post(&answer, &json!({ "answer": "give", "credential": credential, "to": "worker" })).await;
    until_said(&client, &agent, "find it in $DB_PASSWORD").await;
    say(&client, &agent, "shell test \"$DB_PASSWORD\" = pl4nted && echo it fits").await;
    until_said(&client, &agent, "it fits\\n[0]").await;
    let said = transcript(&client, &agent).await;
    assert!(!said.iter().any(|(kind, text)| kind != "message" && text.contains("pl4nted")), "{said:?}");
}
