//! The real program, in its own folder, with a fake agent that also runs as a real program.

use std::{
    net::SocketAddr,
    path::Path,
    process::{ExitStatus, Stdio},
    time::Duration,
};

use huxflux_hub::{Hub, Limits, Settings};
use huxflux_testkit::{
    Client, Port, copy_kept,
    fake_agent::{ARGUMENTS, SWITCH},
    keep,
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, Command},
    time::{sleep, timeout},
};

/// Less than the 30 seconds after which a test is stopped, or nobody learns what it waited for.
pub(crate) const SOON: Duration = Duration::from_secs(25);

pub(crate) struct Computer {
    pub(crate) home: TempDir,
    pub(crate) address: SocketAddr,
    /// The hub needs the same one again after a restart.
    pub(crate) _port: Port,
}

impl Computer {
    pub(crate) async fn new() -> Self {
        Self::with("").await
    }

    /// With an agent that has these quirks.
    pub(crate) async fn with(quirks: &str) -> Self {
        let computer = Self::untouched(quirks).await;
        let folder = computer.home.path().join("hub");
        tokio::fs::create_dir(&folder).await.unwrap();
        let database = folder.join("hub.db");
        if !copy_kept("hub", &database) {
            let listen = SocketAddr::from(([127, 0, 0, 1], 0));
            drop(Hub::open(Settings { home: folder, listen, files: Limits::default() }).await.unwrap());
            keep("hub", &database);
        }
        computer
    }

    /// Where the hub never ran, so its first start takes longer.
    pub(crate) async fn untouched(quirks: &str) -> Self {
        let home = TempDir::new().unwrap();
        let fake = json!({
            "name": "fake", "title": "Fake", "arguments": ARGUMENTS, "environment": { SWITCH: quirks },
            "program": std::env::current_exe().unwrap(), "needs": {},
        });
        write_settings(home.path(), &json!({ "harnesses": [fake] })).await;
        let port = Port::hold();
        Self { home, address: port.address, _port: port }
    }

    pub(crate) fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_huxflux"));
        command.args(arguments).env("HUXFLUX_HOME", self.home.path());
        command.env("HUXFLUX_LISTEN", self.address.to_string()).kill_on_drop(true);
        command
    }

    /// Returns once the process says that it is ready.
    pub(crate) async fn start(&self, arguments: &[&str]) -> Child {
        let mut child = self.command(arguments).stdout(Stdio::piped()).spawn().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let line = timeout(SOON, lines.next_line()).await.expect("it should be ready").unwrap();
        assert!(line.is_some(), "{arguments:?} did not start");
        child
    }

    pub(crate) async fn client(&self) -> Client {
        let url = format!("http://{}", self.address);
        let token = self.home.path().join("hub/local-token");
        let answers = async {
            while reqwest::get(format!("{url}/v1/health")).await.is_err() || !token.exists() {
                sleep(Duration::from_millis(10)).await;
            }
        };
        timeout(SOON, answers).await.expect("the hub should answer");
        let client = Client::new(&url, Some(tokio::fs::read_to_string(token).await.unwrap()));
        // Most tests look at what an agent does to this computer.
        client
            .post(
                "/v1/access",
                &json!({ "scope": "default", "access": { "runs_in": "machine", "level": "full" } }),
            )
            .await;
        client
    }
}

pub(crate) async fn write_settings(home: &Path, settings: &Value) {
    tokio::fs::write(home.join("settings.json"), settings.to_string()).await.unwrap();
}

/// Reads until the data is as wanted.
pub(crate) async fn until(client: &Client, path: &str, wanted: impl Fn(&Value) -> bool) -> Value {
    let waiting = async {
        loop {
            let (_, data) = client.get(path).await;
            if wanted(&data) {
                return data;
            }
            sleep(Duration::from_millis(10)).await;
        }
    };
    match timeout(SOON, waiting).await {
        Ok(data) => data,
        Err(late) => panic!("{late}: {path} is {}", client.get(path).await.1),
    }
}

/// The only machine, once it is connected.
pub(crate) async fn machine(client: &Client) -> String {
    let machines = until(client, "/v1/machines", |machines| machines[0]["connected"] == true).await;
    machines[0]["id"].as_str().unwrap().to_owned()
}

pub(crate) async fn agent(client: &Client, machine: &str) -> String {
    let new = json!({ "name": "worker", "harness": "fake", "machine": machine });
    client.post("/v1/agents", &new).await["id"].as_str().unwrap().to_owned()
}

pub(crate) async fn say(client: &Client, agent: &str, text: &str) {
    client.post(&format!("/v1/agents/{agent}/messages"), &json!({ "text": text })).await;
}

/// The kind and text of everything in the transcript, oldest first.
pub(crate) async fn transcript(client: &Client, agent: &str) -> Vec<(String, String)> {
    let (_, entries) = client.get(&format!("/v1/agents/{agent}/transcript?limit=200")).await;
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let entries = entries.as_array().unwrap().iter().rev();
    entries.map(|entry| (text(&entry["kind"]), text(&entry["content"]["text"]))).collect()
}

/// The process of this kind that `parent` started.
pub(crate) async fn child_of(parent: &Child, kind: &str) -> u32 {
    let pattern = format!("huxflux {kind} ");
    let parent = parent.id().unwrap().to_string();
    let find = async {
        loop {
            let found = Command::new("pgrep").args(["-P", &parent, "-f", &pattern]).output().await.unwrap();
            if let Ok(process) = String::from_utf8(found.stdout).unwrap().trim().parse() {
                return process;
            }
            sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(SOON, find).await.unwrap_or_else(|_| panic!("there should be a {kind}"))
}

pub(crate) async fn signal(process: u32, name: &str) {
    let sent = Command::new("kill").args([&format!("-{name}"), &process.to_string()]).status().await;
    assert!(sent.unwrap().success());
}

pub(crate) async fn ended(mut child: Child) -> ExitStatus {
    timeout(SOON, child.wait()).await.expect("it should stop").unwrap()
}

/// What it prints.
pub(crate) async fn git(folder: &Path, arguments: &[&str]) -> String {
    let mut git = Command::new("git");
    git.args(["-c", "user.name=Test", "-c", "user.email=test@example.com", "-C"]).arg(folder);
    let done = git.args(arguments).output().await.unwrap();
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    String::from_utf8(done.stdout).unwrap()
}

/// A repository in the folder `repository`, with `a.txt` on the branch `main`.
pub(crate) async fn repository(computer: &Computer, client: &Client, machine: &str) -> String {
    let folder = computer.home.path().join("repository");
    tokio::fs::create_dir(&folder).await.unwrap();
    tokio::fs::write(folder.join("a.txt"), "one\n").await.unwrap();
    git(&folder, &["init", "--quiet", "--initial-branch", "main"]).await;
    git(&folder, &["add", "."]).await;
    git(&folder, &["commit", "--quiet", "--message", "first"]).await;
    let id = client.post("/v1/repositories", &json!({ "name": "app" })).await["id"].clone();
    let id = id.as_str().unwrap().to_owned();
    let place = json!({ "machine": machine, "folder": folder });
    client.post(&format!("/v1/repositories/{id}/folder"), &place).await;
    id
}

/// Adds the plugin in a folder and approves it. Returns once it runs or failed.
pub(crate) async fn install(client: &Client, folder: &Path, id: &str) -> Value {
    client.post("/v1/plugins", &json!({ "from": folder })).await;
    let find = |plugins: &Value| {
        plugins.as_array().unwrap().iter().find(|plugin| plugin["id"] == id).unwrap().clone()
    };
    let copy = find(&client.get("/v1/plugins").await.1)["waiting"]["copy"].take();
    client.post(&format!("/v1/plugins/{id}/approve"), &json!({ "copy": copy })).await;
    let is_settled = |plugins: &Value| {
        let plugin = find(plugins);
        plugin["is_running"] == true || !plugin["problem"].is_null()
    };
    find(&until(client, "/v1/plugins", is_settled).await)
}
