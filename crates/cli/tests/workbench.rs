//! Files and terminals of a workspace as an app uses them: a real hub and runner, and only HTTP in between.
#![cfg(target_os = "linux")]

use crate::support::{Computer, agent, git, machine, repository, signal, until};
use base64::{Engine, engine::general_purpose::STANDARD};
use huxflux_testkit::{Client, Events, Port};
use reqwest::Method;
use serde_json::{Value, json};
use tokio::process::Child;

pub(crate) struct Bench {
    _computer: Computer,
    _hub: Child,
    runner: Child,
    pub(crate) client: Client,
    pub(crate) path: String,
    pub(crate) folder: std::path::PathBuf,
}

pub(crate) async fn bench() -> Bench {
    let computer = Computer::new().await;
    let hub = computer.start(&["hub"]).await;
    let runner = computer.start(&["runner"]).await;
    let client = computer.client().await;
    let machine = machine(&client).await;
    agent(&client, &machine).await;
    let workspaces = until(&client, "/v1/workspaces", |all| all[0]["state"] == "ready").await;
    let path = format!("/v1/workspaces/{}", workspaces[0]["id"].as_str().unwrap());
    let folder = workspaces[0]["folder"].as_str().unwrap().into();
    Bench { _computer: computer, _hub: hub, runner, client, path, folder }
}

impl Bench {
    async fn read(&self, path: &str) -> Value {
        let (status, reply) =
            self.client.send(Method::GET, &format!("{}/{path}", self.path), &Value::Null).await;
        assert!(status.is_success(), "{path}: {status} {reply}");
        reply
    }

    async fn refused(&self, method: Method, path: &str, content: &Value) -> (u16, String) {
        self.client.refused(method, &format!("{}/{path}", self.path), content).await
    }
}

/// Reads until everything together has `wanted`. Returns the last ID too.
async fn printed(events: &mut Events, wanted: &str) -> (u64, String) {
    let mut content = Vec::new();
    loop {
        let frame = events.next().await.unwrap();
        assert_eq!(frame.kind, "output", "{frame:?}");
        content.extend(STANDARD.decode(frame.data["base64"].as_str().unwrap()).unwrap());
        let text = String::from_utf8_lossy(&content);
        if text.contains(wanted) {
            return (frame.id.unwrap(), text.into_owned());
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_app_looks_at_the_files() {
    let bench = bench().await;
    tokio::fs::create_dir(bench.folder.join("src")).await.unwrap();
    tokio::fs::write(bench.folder.join("src/a b.txt"), "one\n").await.unwrap();
    let entry = |name: &str, kind: &str, size: Value| json!({ "name": name, "kind": kind, "link": false, "size": size });
    assert_eq!(
        bench.read("folder").await,
        json!({ "entries": [entry("src", "folder", Value::Null)], "left_out": 0 })
    );
    assert_eq!(bench.read("folder?path=src").await["entries"], json!([entry("a b.txt", "file", json!(4))]));
    let text = json!({ "size": 4, "type": "text", "text": "one\n", "cut": false });
    assert_eq!(bench.read("file?path=src/a%20b.txt").await, text);
    assert_eq!(bench.read("files?text=b.txt").await, json!({ "paths": ["src/a b.txt"], "complete": true }));

    let none = &Value::Null;
    for (path, expected) in [
        ("file?path=../x", (400, "invalid_path")),
        ("file?path=nothing", (404, "file_missing")),
        ("file", (400, "invalid_query")),
    ] {
        assert_eq!(bench.refused(Method::GET, path, none).await, (expected.0, expected.1.into()), "{path}");
    }
    let unknown = "/v1/workspaces/wsp_00000000000070008000000000000000/folder";
    let refused = bench.client.refused(Method::GET, unknown, none).await;
    assert_eq!(refused, (404, "workspace_not_found".into()));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_app_finds_files_before_the_first_message() {
    let computer = Computer::new().await;
    let _hub = computer.start(&["hub"]).await;
    let client = computer.client().await;
    let runner = computer.start(&["runner"]).await;
    let machine = machine(&client).await;
    let known = repository(&computer, &client, &machine).await;
    let url = json!({ "name": "far", "url": "https://example.com/far.git" });
    let far = client.post("/v1/repositories", &url).await["id"].take();
    let path = |id: &str, rest: &str| format!("/v1/repositories/{id}/files?machine={machine}{rest}");
    let first = path(&known, "&text=a&folders=true");
    let (_, found) = client.send(Method::GET, &first, &Value::Null).await;
    assert_eq!(found, json!({ "paths": ["a.txt"], "complete": true }));
    let refused = async |path: String| client.refused(Method::GET, &path, &Value::Null).await;
    assert_eq!(refused(path(far.as_str().unwrap(), "")).await, (404, "no_copy_on_machine".into()));
    assert_eq!(refused(path(&known, "&base=nothing")).await, (404, "base_missing".into()));
    let unknown = path("rep_00000000000070008000000000000000", "");
    assert_eq!(refused(unknown).await, (404, "repository_not_found".into()));
    drop(runner);
    until(&client, "/v1/machines", |machines| machines[0]["connected"] == false).await;
    assert_eq!(refused(path(&known, "")).await.1, "machine_not_connected");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_app_adds_a_repository_with_one_of_its_branches_as_the_base() {
    let computer = Computer::new().await;
    let _hub = computer.start(&["hub"]).await;
    let _runner = computer.start(&["runner"]).await;
    let client = computer.client().await;
    let machine = machine(&client).await;
    let id = repository(&computer, &client, &machine).await;
    client.send(Method::DELETE, &format!("/v1/repositories/{id}"), &Value::Null).await;
    let folder = computer.home.path().join("repository");
    git(&folder, &["branch", "develop"]).await;

    let folder = folder.to_str().unwrap();
    let path = |rest: &str| format!("/v1/lines?machine={machine}{rest}");
    let (_, found) = client.send(Method::GET, &path(&format!("&folder={folder}")), &Value::Null).await;
    let names: Vec<_> = found["lines"].as_array().unwrap().iter().map(|line| &line["name"]).collect();
    assert_eq!(names, ["main", "develop"]);
    let refused = async |path: String| client.refused(Method::GET, &path, &Value::Null).await.1;
    assert_eq!(refused(path(&format!("&folder={folder}/gone"))).await, "folder_missing");
    assert_eq!(refused(path("")).await, "no_repository");
    assert_eq!(refused(path("&url=--upload-pack=sh")).await, "invalid_url");
    assert_eq!(refused(format!("/v1/lines?folder={folder}")).await, "no_machine");

    let place = json!({ "machine": machine, "folder": folder });
    let new = json!({ "name": "app", "folder": place, "base": "develop" });
    let added = client.post("/v1/repositories", &new).await;
    assert_eq!((&added["id"], &added["came_back"]), (&json!(id), &json!(true)));
    assert_eq!(client.get("/v1/repositories").await.1[0]["base"], "develop");

    let change = json!({ "stop_programs": true });
    assert_eq!(client.send(Method::PATCH, "/v1/archiving", &change).await.0.as_u16(), 204);
    let now = json!({ "archive_merged": false, "stop_programs": true });
    assert_eq!(client.get("/v1/archiving").await.1, now);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_app_sets_up_a_repository_and_runs_its_program() {
    let computer = Computer::new().await;
    let _hub = computer.start(&["hub"]).await;
    let _runner = computer.start(&["runner"]).await;
    let client = computer.client().await;
    let machine = machine(&client).await;
    let id = repository(&computer, &client, &machine).await;
    let settings = format!("/v1/repositories/{id}");
    let change = async |base: Value| {
        let content = json!({ "name": "shop", "base": base });
        client.send(Method::PUT, &settings, &content).await.0.as_u16()
    };
    assert_eq!(change(json!("nothing")).await, 204);
    let known = client.get("/v1/repositories").await.1[0].take();
    assert_eq!((&known["name"], &known["base"]), (&json!("shop"), &json!("nothing")));
    assert_eq!(known["folders"][0]["machine"], json!(machine));
    let files = format!("{settings}/files?machine={machine}&text=a");
    assert_eq!(client.refused(Method::GET, &files, &Value::Null).await, (404, "base_missing".into()));
    assert_eq!(change(Value::Null).await, 204);

    let new = json!({ "name": "worker", "harness": "fake", "machine": machine, "repository": id });
    client.post("/v1/agents", &new).await;
    let ready = until(&client, "/v1/workspaces", |all| all[0]["state"] == "ready").await;
    let terminals = format!("/v1/workspaces/{}/terminals", ready[0]["id"].as_str().unwrap());
    let run = json!({ "size": { "columns": 80, "rows": 24 }, "runs": "run_script" });
    assert_eq!(client.refused(Method::POST, &terminals, &run).await, (409, "no_run_script".into()));

    let script = json!({ "script": "echo serves $(ls); exec sleep 1000" });
    client.post(&format!("{settings}/run-script"), &script).await;
    assert_eq!(client.get(&format!("{settings}/run-script")).await.1, script);
    let opened = client.post(&terminals, &run).await;
    assert_eq!(opened["runs"], "run_script");
    let output = format!("{terminals}/{}/output", opened["id"].as_str().unwrap());
    printed(&mut client.follow_at(&output).await, "serves a.txt").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_app_uses_a_terminal_and_comes_back_to_it() {
    let bench = bench().await;
    // Agents have no limits in these tests, so neither has this one.
    let new = json!({ "size": { "columns": 80, "rows": 24 } });
    let terminals = format!("{}/terminals", bench.path);
    let id = bench.client.post(&terminals, &new).await["id"].as_str().unwrap().to_owned();
    let (output, input) = (format!("{terminals}/{id}/output"), format!("{terminals}/{id}/input"));
    let mut events = bench.client.follow_at(&output).await;
    bench.client.post(&input, &json!({ "text": "pwd; echo one$((1 + 1))\r" })).await;
    let (newest, text) = printed(&mut events, "one2").await;
    assert!(text.contains(bench.folder.to_str().unwrap()), "{text}");
    drop(events);

    bench.client.post(&input, &json!({ "text": "echo two$((1 + 1))\r" })).await;
    let mut events = bench.client.follow_at(&format!("{output}?after={newest}")).await;
    let (_, news) = printed(&mut events, "two2").await;
    assert!(!news.contains("one2"), "{news}");
    let size = json!({ "columns": 100, "rows": 30 });
    bench.client.post(&format!("{terminals}/{id}/size"), &size).await;
    let open = bench.read("terminals").await["data"].take();
    assert_eq!(
        (&open[0]["size"], &open[0]["limited"], &open[0]["ended"]),
        (&size, &json!(false), &Value::Null)
    );

    bench.client.post(&input, &json!({ "text": "exit 4\r" })).await;
    let ended = loop {
        let frame = events.next().await.unwrap();
        if frame.kind == "ended" {
            break frame.data;
        }
    };
    assert_eq!(ended, json!({ "exit": 4 }));
    assert_eq!(events.next().await, None, "the stream ends too");
    let gone = format!("terminals/{id}");
    let (status, _) =
        bench.client.send(Method::DELETE, &format!("{}/{gone}", bench.path), &Value::Null).await;
    assert_eq!(status.as_u16(), 204);
    let refused = bench.refused(Method::GET, &format!("{gone}/output"), &Value::Null).await;
    assert_eq!(refused, (404, "terminal_not_found".into()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_that_was_removed_sees_nothing_more_of_a_terminal() {
    let bench = bench().await;
    let code = bench.client.post("/v1/pairing-codes", &json!({ "device": "client" })).await["code"].clone();
    let paired = bench.client.post("/v1/clients/pair", &json!({ "code": code, "name": "phone" })).await;
    let phone = Client::new(bench.client.url(), Some(paired["token"].as_str().unwrap().into()));
    let new = json!({ "size": { "columns": 80, "rows": 24 } });
    let terminals = format!("{}/terminals", bench.path);
    let id = bench.client.post(&terminals, &new).await["id"].as_str().unwrap().to_owned();
    let mut events = phone.follow_at(&format!("{terminals}/{id}/output")).await;
    bench.client.post(&format!("{terminals}/{id}/input"), &json!({ "text": "echo a$((1 + 1))\r" })).await;
    printed(&mut events, "a2").await;
    let client = paired["id"].as_str().unwrap();
    let removed = bench.client.send(Method::DELETE, &format!("/v1/clients/{client}"), &Value::Null).await;
    assert!(removed.0.is_success(), "{removed:?}");
    while events.next().await.is_some() {}
}

#[tokio::test(flavor = "multi_thread")]
async fn a_machine_that_is_away_is_said_at_once() {
    let bench = bench().await;
    signal(bench.runner.id().unwrap(), "KILL").await;
    until(&bench.client, "/v1/machines", |machines| machines[0]["connected"] == false).await;
    let refused = bench.refused(Method::GET, "folder", &Value::Null).await;
    assert_eq!(refused, (409, "machine_not_connected".into()));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_user_commits_and_pushes_the_work() {
    let computer = Computer::new().await;
    let _hub = computer.start(&["hub"]).await;
    let _runner = computer.start(&["runner"]).await;
    let client = computer.client().await;
    let machine = machine(&client).await;
    let repository = repository(&computer, &client, &machine).await;
    let (own, other) = (computer.home.path().join("repository"), computer.home.path().join("other.git"));
    git(&own, &["init", "--quiet", "--bare", other.to_str().unwrap()]).await;
    git(&own, &["remote", "add", "origin", other.to_str().unwrap()]).await;
    for (name, value) in [("user.name", "Me"), ("user.email", "me@example.com"), ("commit.gpgsign", "false")]
    {
        git(&own, &["config", name, value]).await;
    }
    let new = json!({ "name": "worker", "harness": "claude", "machine": machine, "repository": repository });
    client.post("/v1/agents", &new).await;
    let all = until(&client, "/v1/workspaces", |all| all[0]["state"] == "ready").await;
    let path = format!("/v1/workspaces/{}", all[0]["id"].as_str().unwrap());
    let folder: std::path::PathBuf = all[0]["folder"].as_str().unwrap().into();

    let commit = format!("{path}/commit");
    let nothing = client.refused(Method::POST, &commit, &json!({ "message": "Work" })).await;
    assert_eq!(nothing, (409, "nothing_to_commit".into()));
    let empty = client.refused(Method::POST, &commit, &json!({ "message": " " })).await;
    assert_eq!(empty, (400, "invalid_message".into()));
    tokio::fs::write(folder.join("new.txt"), "new\n").await.unwrap();
    let hook = own.join(".git/hooks/pre-commit");
    tokio::fs::create_dir_all(hook.parent().unwrap()).await.unwrap();
    tokio::fs::write(&hook, "#!/bin/sh\necho not good enough; exit 1\n").await.unwrap();
    tokio::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).await.unwrap();
    let refused = client.refused(Method::POST, &commit, &json!({ "message": "Work" })).await;
    assert_eq!(refused, (409, "checks_failed".into()));
    assert_eq!(client.send(Method::DELETE, &commit, &Value::Null).await.0, 204);
    let made =
        client.post(&commit, &json!({ "message": "Add a file", "without_checks": true })).await["commit"]
            .clone();
    assert_eq!(git(&folder, &["log", "-1", "--format=%an %s"]).await.trim(), "Me Add a file");

    let sent = client.post(&format!("{path}/push"), &json!({})).await;
    let line = git(&folder, &["branch", "--show-current"]).await.trim().to_owned();
    assert_eq!(sent, json!({ "address": other, "line": line, "commit": made }));
    assert_eq!(json!(git(&other, &["rev-parse", &line]).await.trim()), made);
}

/// Not a part of what events describe, so an app can only ask again.
pub(crate) async fn running(client: &Client, which: &str, wanted: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..1000 {
        let (_, list) = client.get(&format!("/v1/processes{which}")).await;
        if wanted(&list) {
            return list;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("nothing came")
}

#[tokio::test(flavor = "multi_thread")]
async fn an_app_finds_what_runs_and_stops_it() {
    let bench = bench().await;
    let machine = machine(&bench.client).await;
    let agent = bench.client.get("/v1/agents").await.1[0]["id"].as_str().unwrap().to_owned();
    let terminals = format!("{}/terminals", bench.path);
    let new = json!({ "size": { "columns": 80, "rows": 24 } });
    let id = bench.client.post(&terminals, &new).await["id"].as_str().unwrap().to_owned();
    let held = Port::hold();
    let port = held.address.port();
    let text = format!("API_TOKEN=hunter2 python3 -m http.server {port} --bind 127.0.0.1\r");
    bench.client.post(&format!("{terminals}/{id}/input"), &json!({ "text": text })).await;

    let is_serving = |list: &Value| list["processes"][0]["ports"][0]["port"] == port;
    let list = running(&bench.client, &format!("?agent={agent}"), is_serving).await;
    let shown = &list["processes"][0];
    let expected = json!([machine, agent, null, "terminal", id, format!("http.server {port}")]);
    let named = ["machine", "agent", "project", "started_by", "terminal", "name"].map(|name| &shown[name]);
    assert_eq!(json!(named), expected);
    assert_eq!(shown["ports"], json!([{ "port": port, "reach": "this_computer" }]));
    assert!(!list.to_string().contains("hunter2"), "{list}");
    let nobody = "prj_00000000000070008000000000000000";
    let other = bench.client.get(&format!("/v1/processes?project={nobody}")).await.1;
    assert_eq!(other, json!({ "processes": [], "missing": [] }));

    let one = format!("processes/{}", shown["id"].as_str().unwrap());
    let (status, _) = bench.client.send(Method::DELETE, &format!("{}/{one}", bench.path), &Value::Null).await;
    assert_eq!(status.as_u16(), 204);
    let refused = bench.refused(Method::DELETE, &one, &Value::Null).await;
    assert_eq!(refused, (404, "process_not_found".into()));

    let Bench { mut runner, client, .. } = bench;
    runner.kill().await.unwrap();
    let is_missing = |list: &Value| list["missing"][0].is_object();
    let list = running(&client, &format!("?machine={machine}"), is_missing).await;
    assert_eq!(list["missing"][0]["code"], "machine_not_connected");
}
