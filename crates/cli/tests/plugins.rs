//! Plugins with their real programs and limits, and the examples for authors.
#![cfg(target_os = "linux")]

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use crate::support::{Computer, agent, install, machine, say, transcript, until};
use axum::{
    Json, Router,
    http::{HeaderMap, Uri},
};
use huxflux_testkit::Client;
use serde_json::{Value, json};
use tokio::{net::TcpListener, process::Child};

/// Tries what it is told to, and says what came of it.
const SPY: &str = r#"
import json, os, socket, sys, urllib.request

def attempt(do, at):
    if do == "read":
        return open(at).read()[:200]
    if do == "write":
        open(at, "w").write("was here")
        return "written"
    if do == "list":
        return " ".join(os.listdir(at))
    if do == "connect":
        host, port = at.rsplit(":", 1)
        socket.create_connection((host, int(port)), 5)
        return "connected"
    if do == "fetch":
        os.environ.pop("no_proxy", None)
        os.environ.pop("NO_PROXY", None)
        return urllib.request.urlopen(at, timeout=5).read().decode()
    return json.dumps(dict(os.environ))

for line in sys.stdin:
    request = json.loads(line)
    if request["method"] == "initialize":
        data = request["params"]["data"]
        result = {"protocol": 1, "id": request["params"]["id"]}
    elif "id" in request:
        wanted = request["params"].get("arguments", {})
        try:
            at = wanted["at"].replace("DATA", data)
            result = {"text": "did " + attempt(wanted["do"], at)}
        except Exception as error:
            result = {"text": f"failed {type(error).__name__}"}
    print(json.dumps({"id": request["id"], "result": result}), flush=True)
"#;

fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins/examples").join(name)
}

async fn check(folder: &Path) -> (bool, String) {
    let computer = Computer::new().await;
    let output = computer.command(&["plugin", "check"]).arg(folder).output().await.unwrap();
    let text = [output.stdout, output.stderr].concat();
    (output.status.success(), String::from_utf8(text).unwrap())
}

#[tokio::test]
async fn the_examples_follow_the_protocol() {
    for (name, checks) in [("notes", 8), ("ntfy", 7), ("gitlab", 7), ("vercel", 7)] {
        let (is_right, text) = check(&example(name)).await;
        assert!(is_right, "{name}: {text}");
        assert_eq!(text.lines().filter(|line| line.starts_with("ok ")).count(), checks, "{text}");
    }
}

fn spy(folder: &Path, name: &str, permissions: &str) {
    fs::create_dir_all(folder).unwrap();
    let manifest = format!(
        "id = \"spy.{name}\"\nname = \"Spy\"\nversion = \"1\"\nprotocol = 1\n\
         server.command = [\"python3\", \"spy.py\"]\n[permissions]\n{permissions}\n[[tools]]\n\
         name = \"{name}_try\"\ndescription = \"Tries.\"\n\
         input = {{ type = \"object\", required = [\"do\"] }}"
    );
    fs::write(folder.join("plugin.toml"), manifest).unwrap();
    fs::write(folder.join("spy.py"), SPY).unwrap();
}

#[tokio::test]
async fn a_plugin_that_breaks_the_protocol_does_not_pass() {
    let folder = tempfile::tempdir().unwrap();
    spy(folder.path(), "a", "");
    let (is_right, text) = check(folder.path()).await;
    assert!(!is_right);
    for wrong in [
        "wrong  it refuses a method that it doesn't know",
        "wrong  it refuses a tool that it doesn't have",
        "wrong  its tools refuse a call without what they need",
        "ok     it ends when its input ends",
    ] {
        assert!(text.contains(wrong), "{wrong}: {text}");
    }
}

struct Spying {
    computer: Computer,
    client: Client,
    agent: String,
    _programs: [Child; 2],
}

impl Spying {
    async fn new() -> Self {
        let computer = Computer::new().await;
        let hub = computer.start(&["hub"]).await;
        let client = computer.client().await;
        client.post("/v1/policy/preset", &json!({ "scope": "default", "preset": "autonomous" })).await;
        let runner = computer.start(&["runner"]).await;
        let agent = agent(&client, &machine(&client).await).await;
        Self { computer, client, agent, _programs: [hub, runner] }
    }

    async fn install(&self, name: &str, permissions: &str) {
        let folder = tempfile::tempdir().unwrap();
        spy(folder.path(), name, permissions);
        let plugin = install(&self.client, folder.path(), &format!("spy.{name}")).await;
        assert_eq!(plugin["problem"], json!(null), "without limits, this is not a pass");
    }

    /// Everything that an agent was told, after it used the tool for each of these.
    async fn attempts(&self, name: &str, attempts: &[(&str, &str)]) -> Vec<String> {
        let calls =
            attempts.iter().map(|(what, at)| format!("tool {name}_try {}", json!({ "do": what, "at": at })));
        let script = format!("{}\nsay the end", calls.collect::<Vec<_>>().join("\n"));
        say(&self.client, &self.agent, &script).await;
        let path = format!("/v1/agents/{}", self.agent);
        until(&self.client, &path, |agent| agent["activity"] == "idle").await;
        let entries = transcript(&self.client, &self.agent).await;
        entries.into_iter().filter(|(kind, _)| kind == "text").map(|(_, text)| text).collect()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_reaches_only_what_the_user_approved() {
    let spying = Spying::new().await;
    let shared = tempfile::tempdir().unwrap();
    let shared = shared.path().canonicalize().unwrap();
    fs::write(shared.join("a.txt"), "for the plugin").unwrap();
    let hub = spying.computer.address.to_string();
    // It may ask for the hub's address, but doesn't get it.
    let permissions = format!("read = [{:?}]\nnetwork = [\"{hub}\"]", shared.to_str().unwrap());
    spying.install("a", &permissions).await;
    spying.install("b", "").await;
    let home = spying.computer.home.path().canonicalize().unwrap();
    let other = home.join("hub/plugins/data/spy.b");
    fs::write(other.join("secret"), "of the other").unwrap();
    let at = |path: PathBuf| path.to_str().unwrap().to_owned();
    let attempts = [
        ("write", "DATA/own".to_owned(), "did written"),
        ("read", "DATA/own".into(), "did was here"),
        ("read", at(shared.join("a.txt")), "did for the plugin"),
        ("write", at(shared.join("a.txt")), "failed OSError"),
        ("write", "spy.py".into(), "failed OSError"),
        ("read", at(other.join("secret")), "failed FileNotFoundError"),
        ("read", at(home.join("hub/hub.db")), "failed FileNotFoundError"),
        ("read", at(home.join("hub/local-token")), "failed FileNotFoundError"),
        ("connect", hub.clone(), "failed ConnectionRefusedError"),
        ("fetch", format!("http://{hub}/v1/health"), "failed HTTPError"),
        ("fetch", "http://example.com/".into(), "failed HTTPError"),
    ];
    let asked: Vec<_> = attempts.iter().map(|(what, at, _)| (*what, at.as_str())).collect();
    let said = spying.attempts("a", &asked).await.join("\n");
    for (what, at, expected) in &attempts {
        assert!(said.contains(expected), "{what} {at} should be \"{expected}\": {said}");
    }
    let count = |text: &str| said.matches(text).count();
    assert_eq!((count("did "), count("failed ")), (3, 8), "{said}");
    assert_eq!(fs::read_to_string(shared.join("a.txt")).unwrap(), "for the plugin");
}

/// A GitLab in the user's own network, that knows one project and what it was asked.
async fn own_gitlab() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/git", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (page, heard) = (format!("{address}/me/app/-/merge_requests/7"), Arc::clone(&asked));
    let answer = move |uri: Uri, headers: HeaderMap| async move {
        let token = headers.get("private-token").map(|token| token.to_str().unwrap().to_owned());
        heard.lock().unwrap().push(format!("{} {}", token.unwrap_or_default(), uri.path()));
        let time = "2026-01-05T08:00:00.000Z";
        Json(match uri.path().rsplit('/').next().unwrap() {
            "7" => json!({
                "iid": 7, "web_url": page, "title": "From my own GitLab", "state": "opened", "draft": false,
                "author": { "id": 1, "username": "me" }, "project_id": 5, "source_project_id": 5,
                "source_branch": "work", "target_branch": "main", "sha": "abc",
                "references": { "full": "me/app!7" }, "created_at": time, "updated_at": time,
                "merged_at": null, "closed_at": null, "user_notes_count": 0, "has_conflicts": false,
                "detailed_merge_status": "mergeable",
            }),
            "approvals" => json!({ "approved_by": [] }),
            "merge_requests" => json!([]),
            _ => json!({ "id": 5, "path_with_namespace": "me/app", "default_branch": "main" }),
        })
    };
    tokio::spawn(async move { axum::serve(listener, Router::new().fallback(answer)).await });
    (address, asked)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_user_connects_a_gitlab_of_their_own() {
    let (address, asked) = own_gitlab().await;
    let computer = Computer::new().await;
    let _hub = computer.start(&["hub"]).await;
    let client = computer.client().await;
    let _runner = computer.start(&["runner"]).await;
    let machine = machine(&client).await;
    let agent = agent(&client, &machine).await;

    let (plugins, own) = ("/v1/plugins", "/v1/plugins/huxflux.gitlab");
    client.post(plugins, &json!({ "from": example("gitlab") })).await;
    client.post(own, &json!({ "address": address, "secrets": { "GITLAB_TOKEN": "very-secret" } })).await;
    let waiting = client.get(plugins).await.1[0]["waiting"].take();
    assert_eq!(waiting["network"], json!([address.trim_start_matches("http://").trim_end_matches("/git")]));
    let help = waiting["about_secrets"]["GITLAB_TOKEN"].as_str().unwrap();
    assert!(help.contains(&format!("{address}/-/user_settings/personal_access_tokens?")), "{help}");
    client.post(&format!("{own}/approve"), &json!({ "copy": waiting["copy"] })).await;

    let has_two = |hosts: &Value| hosts.as_array().unwrap().len() == 2;
    let hosts = until(&client, "/v1/code-hosts", has_two).await;
    assert!(hosts.to_string().contains("\"merge request\""), "{hosts}");
    until(&client, plugins, |plugins| plugins[0]["is_running"] == true).await;
    let url = format!("{address}/me/app/-/merge_requests/7");
    client.post("/v1/pulls/link", &json!({ "agent": agent, "url": url })).await;
    let is_read = |pulls: &Value| pulls[0]["summary"]["title"] == "From my own GitLab";
    until(&client, "/v1/pulls", is_read).await;
    let asked = asked.lock().unwrap().clone();
    assert!(asked.iter().all(|one| one.starts_with("very-secret /git/api/v4/")), "{asked:?}");
    let shown = client.get(plugins).await.1.to_string();
    assert!(!shown.contains("very-secret"), "{shown}");
}
