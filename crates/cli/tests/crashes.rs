//! Real processes that are killed, and a real server that the user wants to be told at.
#![cfg(unix)]
#![cfg_attr(not(target_os = "linux"), expect(clippy::disallowed_methods, reason = "short test helpers"))]

use std::{
    fs,
    path::Path,
    process::{Output, Stdio},
    time::Duration,
};

use axum::{Router, body::Bytes, extract::State};
use huxflux_testkit::Client;
use reqwest::Method;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::{
    net::TcpListener,
    process::{Child, Command},
    sync::mpsc,
    time::{sleep, timeout},
};

use crate::support::{Computer, SOON, child_of, ended, machine, signal, until};

const MOMENT: Duration = Duration::from_millis(10);

/// What the user's own server is told.
struct Told(mpsc::Receiver<Value>);

impl Told {
    async fn by(client: &Client) -> Self {
        let (sender, told) = mpsc::channel(100);
        let receive = async |State(sender): State<mpsc::Sender<Value>>, body: Bytes| {
            sender.send(serde_json::from_slice(&body).unwrap()).await.unwrap();
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new().fallback(receive).with_state(sender);
        tokio::spawn(async move { axum::serve(listener, app).await });
        let new = json!({ "name": "nas", "way": "webhook", "address": { "url": url } });
        client.post("/v1/notifications/devices", &new).await;
        Self(told)
    }

    async fn next(&mut self) -> Value {
        timeout(SOON, self.0.recv()).await.expect("somebody should be told").unwrap()
    }

    fn nothing_more(&mut self) {
        assert!(self.0.try_recv().is_err());
    }
}

async fn reports(client: &Client, count: usize) -> Value {
    until(client, "/v1/crashes", |all| all.as_array().is_some_and(|all| all.len() == count)).await
}

async fn stop(process: Child, name: &str) {
    signal(process.id().unwrap(), name).await;
    assert!(ended(process).await.success(), "{name}");
}

/// It stops by itself, and has the folder until then.
async fn gone(process: u32) {
    while Command::new("kill").args(["-0", &process.to_string()]).output().await.unwrap().status.success() {
        sleep(MOMENT).await;
    }
}

fn files(home: &Path) -> usize {
    let Ok(files) = fs::read_dir(home.join("crashes")) else { return 0 };
    files.filter(|file| file.as_ref().unwrap().file_name().to_str().unwrap().starts_with("crs_")).count()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_killed_hub_says_so_once_and_has_a_report() {
    let computer = Computer::new().await;
    let parent = computer.command(&[]).spawn().unwrap();
    let client = computer.client().await;
    machine(&client).await;
    let mut told = Told::by(&client).await;
    for count in 1..=2 {
        let hub = child_of(&parent, "hub").await;
        signal(hub, "KILL").await;
        while child_of(&parent, "hub").await == hub {
            sleep(MOMENT).await;
        }
        computer.client().await;
        reports(&client, count).await;
    }
    let message = told.next().await;
    assert_eq!(message["title"], "Huxflux crashed and is running again");
    let home = computer.home.path().to_str().unwrap();
    assert!(!message.to_string().contains(home) && !message.to_string().contains("signal"), "{message}");

    // While the hub runs, it hears about the runner at once.
    signal(child_of(&parent, "runner").await, "KILL").await;
    let all = reports(&client, 3).await;
    let parts: Vec<_> = all.as_array().unwrap().iter().map(|one| one["part"].as_str().unwrap()).collect();
    assert_eq!(parts, ["runner", "hub", "hub"]);
    assert_eq!((&all[1]["ended"]["signal"], &all[1]["lately"]), (&json!(9), &json!(2)));
    let path = format!("/v1/crashes/{}", all[1]["id"].as_str().unwrap());
    let whole = client.get(&path).await.1;
    assert!(whole["log"].as_array().is_some_and(|log| !log.is_empty()), "{whole}");

    let file = client.request(Method::GET, "/v1/diagnostics").send().await.unwrap();
    assert!(file.headers()["content-disposition"].to_str().unwrap().starts_with("attachment"));
    let file = file.text().await.unwrap();
    assert!(file.contains("Crashes: 3") && file.contains("Huxflux runs at"), "{file}");
    assert_eq!(client.send(Method::DELETE, &path, &Value::Null).await.0, 204);
    reports(&client, 2).await;
    assert_eq!(files(computer.home.path()), 2);

    told.nothing_more();
    stop(parent, "TERM").await;
    assert_eq!(files(computer.home.path()), 2, "a stop is no crash");
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_main_process_that_nobody_asked_to_stop_has_crashed() {
    let computer = Computer::new().await;
    for name in ["TERM", "HUP", "INT"] {
        let parent = computer.command(&[]).spawn().unwrap();
        computer.client().await;
        stop(parent, name).await;
    }
    let mut parent = computer.command(&[]).spawn().unwrap();
    let client = computer.client().await;
    assert_eq!(client.get("/v1/crashes").await.1, json!([]));
    let hub = child_of(&parent, "hub").await;
    parent.kill().await.unwrap();
    gone(hub).await;
    let parent = computer.command(&[]).spawn().unwrap();
    let all = reports(&computer.client().await, 1).await;
    assert_eq!(all[0]["part"], "main");
    stop(parent, "TERM").await;
}

/// As when a computer is turned off, and doesn't wait.
#[tokio::test(flavor = "multi_thread")]
async fn one_that_is_killed_while_it_stops_has_not_crashed() {
    let computer = Computer::new().await;
    let mut parent = computer.command(&[]).spawn().unwrap();
    computer.client().await;
    let hub = child_of(&parent, "hub").await;
    signal(hub, "STOP").await;
    signal(parent.id().unwrap(), "TERM").await;
    let asked = async {
        while computer.home.path().join("crashes/running-main.json").exists() {
            sleep(MOMENT).await;
        }
    };
    timeout(SOON, asked).await.expect("it should note that it was asked");
    parent.kill().await.unwrap();
    signal(hub, "CONT").await;
    gone(hub).await;
    let parent = computer.command(&[]).spawn().unwrap();
    assert_eq!(computer.client().await.get("/v1/crashes").await.1, json!([]));
    stop(parent, "TERM").await;
    assert_eq!(files(computer.home.path()), 0);
}

async fn tries(computer: &Computer) -> Output {
    let mut command = computer.command(&["start", "--in-background"]);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    let output = timeout(SOON, command.output()).await.expect("it should end").unwrap();
    assert!(!output.status.success());
    output
}

/// What is broken is the key of the database, so nothing in there can be read.
#[tokio::test(flavor = "multi_thread")]
async fn when_the_hub_cannot_start_the_user_is_told_once() {
    let computer = Computer::new().await;
    let home = computer.home.path();
    let parent = computer.command(&[]).spawn().unwrap();
    let client = computer.client().await;
    let mut told = Told::by(&client).await;
    let alarm = home.join("hub/alarm.sealed");
    let saved = async {
        while fs::metadata(&alarm).map_or(0, |file| file.len()) < 200 {
            sleep(MOMENT).await;
        }
    };
    timeout(SOON, saved).await.expect("the hub should prepare it");
    stop(parent, "TERM").await;
    assert!(!fs::read_to_string(&alarm).unwrap().contains("127.0.0.1"));

    let (key, settings) = (home.join("hub/hub.key"), home.join("settings.json"));
    let right = (fs::read(&key).unwrap(), fs::read(&settings).unwrap());
    fs::write(&settings, "{").unwrap();
    tries(&computer).await;
    fs::write(&settings, right.1).unwrap();
    fs::remove_file(&key).unwrap();
    for _ in 0..3 {
        tries(&computer).await;
    }
    // Where the user sees it, nobody has to be told.
    let seen = computer.command(&[]).output().await.unwrap();
    assert!(String::from_utf8_lossy(&seen.stderr).contains("hub.key"));
    told.nothing_more();
    tries(&computer).await;
    let message = told.next().await;
    assert!(message["title"].as_str().unwrap().starts_with("Huxflux can't start on "), "{message}");
    assert!(!message.to_string().contains(home.to_str().unwrap()));
    tries(&computer).await;
    told.nothing_more();

    let output = computer.command(&["diagnose", "file.txt"]).current_dir(home).output().await.unwrap();
    let said = String::from_utf8(output.stdout).unwrap();
    assert!(said.contains("Nothing was sent") && said.contains("5 reports"), "{said}");
    let file = fs::read_to_string(home.join("file.txt")).unwrap();
    assert!(file.contains("the hub ended with code 1") && file.contains("is missing"), "{file}");

    fs::write(&key, right.0).unwrap();
    let parent = computer.command(&["start", "--in-background"]).spawn().unwrap();
    reports(&computer.client().await, 5).await;
    assert_eq!(told.next().await["title"], "Huxflux crashed and is running again");
    stop(parent, "TERM").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hub_finds_out_about_a_runner_elsewhere() {
    let computer = Computer::new().await;
    let _hub = computer.start(&["hub"]).await;
    let client = computer.client().await;
    let elsewhere = TempDir::new().unwrap();
    let code = client.post("/v1/pairing-codes", &json!({ "device": "machine" })).await["code"].clone();
    let start = || {
        let mut command = computer.command(&["runner"]);
        command.env("HUXFLUX_HOME", elsewhere.path());
        command.env("HUXFLUX_HUB", format!("http://{}", computer.address));
        command
    };
    let mut runner = start().args(["--code", code.as_str().unwrap()]).spawn().unwrap();
    let machine = machine(&client).await;
    runner.kill().await.unwrap();
    let runner = start().spawn().unwrap();
    let all = reports(&client, 1).await;
    assert_eq!((&all[0]["machine"], &all[0]["part"]), (&json!(machine), &json!("runner")));
    assert_eq!(files(elsewhere.path()), 1);
    let path = format!("/v1/crashes/{}", all[0]["id"].as_str().unwrap());
    assert_eq!(client.send(Method::DELETE, &path, &Value::Null).await.0, 204);
    let gone = async {
        while files(elsewhere.path()) > 0 {
            sleep(MOMENT).await;
        }
    };
    timeout(SOON, gone).await.expect("the machine should delete it too");
    stop(runner, "TERM").await;
    let runner = start().spawn().unwrap();
    crate::support::machine(&client).await;
    assert_eq!(client.get("/v1/crashes").await.1, json!([]));
    stop(runner, "TERM").await;
}
