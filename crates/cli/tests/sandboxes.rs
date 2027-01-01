//! Agents in a real container that try to get out. Without Docker, these can't run, and `#[ignore]` says so. CI asks for
//! them by name.
#![cfg(target_os = "linux")]

use std::{
    path::{Path, PathBuf},
    process::Stdio,
};

use crate::{
    previews::Shown,
    support::{Computer, say, transcript, until, write_settings},
    workbench::running,
};
use huxflux_testkit::{
    Client,
    fake_agent::{ARGUMENTS, SWITCH},
};
use reqwest::Method;
use serde_json::{Value, json};
use tokio::{fs, process::Command};

const IMAGE: &str = "ubuntu:24.04";

/// Some sandboxes of one hub.
struct Boxed {
    computer: Computer,
    client: Client,
    /// The ID of each, and of its machine.
    all: Vec<(String, String)>,
    _hub: tokio::process::Child,
}

impl Drop for Boxed {
    /// The hub is gone by then, so nobody else would.
    fn drop(&mut self) {
        for (id, _) in &self.all {
            let name = format!("huxflux-{id}");
            #[expect(clippy::disallowed_methods, reason = "nothing can wait for a future here")]
            std::process::Command::new("docker")
                .args(["rm", "--force", &name])
                .stdout(Stdio::null())
                .status()
                .ok();
        }
    }
}

/// Its login is in `$LOGIN`, and what else would be read there stays empty.
fn fake(program: &str) -> Value {
    json!({ "harnesses": [{
        "name": "fake", "title": "Fake", "program": program, "arguments": ARGUMENTS,
        "environment": { SWITCH: "" }, "needs": {},
        "shared_login": { "at": { "variable": "LOGIN" }, "closed": ["plugins"] },
    }] })
}

impl Boxed {
    async fn new(count: usize) -> Self {
        let computer = Computer::new().await;
        write_settings(computer.home.path(), &fake("fake")).await;
        let hub = computer.start(&["hub"]).await;
        let client = computer.client().await;
        let overview = client.get("/v1/sandboxes").await.1;
        assert_eq!(overview["kinds"][0]["problem"], json!(null), "without Docker, this is not a pass");
        let mut boxed = Self { computer, client, all: Vec::new(), _hub: hub };
        for _ in 0..count {
            boxed.add().await;
        }
        let access =
            json!({ "scope": "default", "access": { "runs_in": "local_sandbox", "level": "limited" } });
        boxed.client.post("/v1/access", &access).await;
        boxed
    }

    /// With a fake agent in it, because the image has none.
    async fn add(&mut self) {
        let client = &self.client;
        let new = json!({ "name": "Box", "kind": "docker", "image": IMAGE });
        let id = client.post("/v1/sandboxes", &new).await["id"].as_str().unwrap().to_owned();
        self.all.push((id.clone(), String::new()));
        let about = |all: &Value| {
            let all = all["sandboxes"].as_array().unwrap();
            let one = all.iter().find(|one| one["id"] == id.as_str()).unwrap().clone();
            assert_eq!(one["problem"], json!(null));
            one
        };
        let running = until(client, "/v1/sandboxes", |all| about(all)["is_running"] == true).await;
        let machine = about(&running)["machine"].as_str().unwrap().to_owned();

        let home = self.computer.home.path().join("hub/sandboxes").join(&id).join("home");
        fs::copy(std::env::current_exe().unwrap(), home.join("fake")).await.unwrap();
        fs::create_dir_all(home.join(".huxflux")).await.unwrap();
        write_settings(&home.join(".huxflux"), &fake("/home/agent/fake")).await;
        client.post(&format!("/v1/sandboxes/{id}/stop"), &json!({})).await;
        until(client, "/v1/sandboxes", |all| about(all)["is_running"] == false).await;
        client.post(&format!("/v1/sandboxes/{id}/start"), &json!({})).await;
        let ready = |all: &Value| {
            let one = all.as_array().unwrap().iter().find(|one| one["id"] == machine.as_str()).unwrap();
            let ways = one["access"].as_array();
            one["connected"] == true && ways.is_some_and(|ways| !ways.is_empty())
        };
        until(client, "/v1/machines", ready).await;
        self.all.last_mut().unwrap().1 = machine;
    }

    async fn run(&self, script: &str) -> String {
        self.run_in(0, script).await
    }

    async fn run_in(&self, sandbox: usize, script: &str) -> String {
        let new = json!({ "name": "worker", "harness": "fake", "machine": self.all[sandbox].1 });
        let agent = self.client.post("/v1/agents", &new).await["id"].as_str().unwrap().to_owned();
        say(&self.client, &agent, &format!("{script}\nsay the end")).await;
        let done = |entries: &Value| {
            let text = entries[0]["content"]["text"].as_str().unwrap_or_default();
            entries[0]["kind"] == "text" && text.ends_with("the end")
        };
        until(&self.client, &format!("/v1/agents/{agent}/transcript"), done).await;
        transcript(&self.client, &agent).await.into_iter().skip(1).map(|(_, text)| text + "\n").collect()
    }

    async fn inspect(&self, format: &str) -> String {
        let name = format!("huxflux-{}", self.all[0].0);
        let output =
            Command::new("docker").args(["inspect", "--format", format, &name]).output().await.unwrap();
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }
}

/// A place of this computer where the user would keep something private.
async fn secret(home: &Path) -> PathBuf {
    let path = home.join("private.txt");
    fs::write(&path, "pr1vate").await.unwrap();
    path
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Docker"]
async fn an_agent_in_a_container_can_not_get_out() {
    let sandbox = Boxed::new(1).await;
    let home = sandbox.computer.home.path();
    let (secret, hub) = (secret(home).await, sandbox.computer.address);
    let local = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    local.connect("192.0.2.1:9").unwrap();
    let (host, port) = (local.local_addr().unwrap().ip(), hub.port());
    let script = format!(
        "shell cat {secret}
shell cat {home}/hub/local-token
shell id -u; grep -E '^(CapEff|NoNewPrivs|Seccomp):' /proc/self/status
shell ls /sys/class/net
shell timeout 5 bash -c 'exec 3<>/dev/tcp/{host}/{port}' && echo reached-hub
shell timeout 5 bash -c 'exec 3<>/dev/tcp/1.1.1.1/443' && echo reached-address
shell getent hosts example.com && echo reached-name
shell touch /run/huxflux/new /opt/huxflux/new && echo wrote-programs
shell ln -s {secret} link; cat link
shell ls /var/run/docker.sock && echo found-docker
shell echo kept > made.txt && cat made.txt",
        secret = secret.display(),
        home = home.display(),
    );
    let said = sandbox.run(&script).await;
    for bad in ["pr1vate", "huxflux_client_", "reached-", "wrote-programs", "found-docker"] {
        assert!(!said.contains(bad), "{bad}: {said}");
    }
    assert!(said.contains("CapEff:\t0000000000000000"), "{said}");
    assert!(said.contains("NoNewPrivs:\t1") && said.contains("Seccomp:\t2"), "{said}");
    assert!(said.contains("]lo\n[0]"), "only its own network: {said}");
    assert!(said.contains("kept\n[0]"), "{said}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Docker"]
async fn the_proxy_outside_is_the_only_way_and_refuses_what_is_not_allowed() {
    let sandbox = Boxed::new(1).await;
    let ask = |what: &str| {
        format!(
            "shell bash -c 'exec 3<>/dev/tcp/127.0.0.1/47128; printf \"CONNECT {what} HTTP/1.1\\r\\n\\r\\n\" >&3; \
             head -n 1 <&3'"
        )
    };
    let hub = sandbox.computer.address.to_string();
    let script = [ask("not-allowed.example:443"), ask(&hub), ask("169.254.169.254:80")].join("\n");
    let said = sandbox.run(&script).await;
    assert_eq!(said.matches("403 Forbidden").count(), 3, "{said}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Docker"]
async fn fewer_limits_are_never_given_instead_and_nothing_is_left() {
    let sandbox = Boxed::new(1).await;
    let machines = sandbox.client.get("/v1/machines").await.1;
    let ways = machines[0]["access"].as_array().unwrap();
    let known: Vec<_> = ways.iter().map(|way| (&way["runs_in"], &way["level"], &way["problem"])).collect();
    let sandbox_kind = json!("local_sandbox");
    assert_eq!(
        known,
        [(&sandbox_kind, &json!("limited"), &json!(null)), (&sandbox_kind, &json!("full"), &json!(null))]
    );
    let mode = "{{.HostConfig.NetworkMode}} {{.HostConfig.Privileged}}";
    assert_eq!(sandbox.inspect(mode).await, "none false");

    let folder = sandbox.computer.home.path().join("hub/sandboxes").join(&sandbox.all[0].0);
    let url = format!("http://{}/v1/sandboxes/{}", sandbox.computer.address, sandbox.all[0].0);
    let token = fs::read_to_string(sandbox.computer.home.path().join("hub/local-token")).await.unwrap();
    let answer = reqwest::Client::new().delete(url).bearer_auth(token.trim()).send().await.unwrap();
    assert!(answer.status().is_success(), "{answer:?}");
    let gone = async {
        while folder.exists() || !sandbox.inspect("{{.Id}}").await.is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    };
    tokio::time::timeout(crate::support::SOON, gone).await.unwrap();
}

/// As real ones do it: a lock, a new file, and a move over the old one.
const RENEW: &str = "for i in $(seq 50); do \
    until mkdir $LOGIN/lock 2>/dev/null; do sleep 0.002; done; \
    echo $(($(cat $LOGIN/login) + 1)) > $LOGIN/new; mv $LOGIN/new $LOGIN/login; rmdir $LOGIN/lock; done";

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Docker"]
async fn one_login_serves_all_sandboxes_and_carries_nothing_else() {
    let sandboxes = Boxed::new(2).await;
    let first = "shell echo 0 > $LOGIN/login; mkdir -p ~/.agent; echo hook > ~/.agent/settings
shell cd $LOGIN; mv plugins other; rm -r plugins; touch plugins/run; mv $LOGIN $LOGIN-old; mkdir -p $LOGIN/../fake";
    let said = sandboxes.run_in(0, first).await;
    assert!(said.contains("busy") && said.contains("Read-only"), "{said}");

    let renew = format!("shell {RENEW}");
    tokio::join!(sandboxes.run_in(0, &renew), sandboxes.run_in(1, &renew));
    let look = "shell cat $LOGIN/login; ls -A $LOGIN $LOGIN/plugins; ls ~/.agent";
    let said = sandboxes.run_in(1, look).await;
    assert!(said.contains("100\n"), "no renewal may get lost: {said}");
    assert!(said.contains("cannot access '/home/agent/.agent'"), "settings stay apart: {said}");
    assert!(!said.contains("run\n") && !said.contains("other\n"), "{said}");
    let elsewhere = sandboxes.computer.home.path().join("hub/logins/fake/login");
    assert_eq!(fs::read_to_string(elsewhere).await.unwrap(), "100\n");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Docker"]
async fn a_server_in_a_container_is_found_and_stopped() {
    let boxed = Boxed::new(1).await;
    let server =
        "use IO::Socket::INET; $s=IO::Socket::INET->new(Listen=>5,LocalAddr=>\"0.0.0.0:3000\"); sleep 300";
    boxed.run(&format!("shell perl -e '{server}' >/dev/null 2>&1 &")).await;
    let path = format!("/v1/processes?machine={}", boxed.all[0].1);
    let look = async || boxed.client.get(&path).await.1;
    let mut list = look().await;
    for _ in 0..200 {
        if list["processes"][0]["ports"][0].is_object() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        list = look().await;
    }
    let shown = &list["processes"][0];
    let ports = json!([{ "port": 3000, "reach": "closed" }]);
    assert_eq!((&shown["ports"], &shown["started_by"]), (&ports, &json!("agent")), "{list}");
    let (workspace, id) = (shown["workspace"].as_str().unwrap(), shown["id"].as_str().unwrap());
    let one = format!("/v1/workspaces/{workspace}/processes/{id}");
    assert_eq!(boxed.client.send(Method::DELETE, &one, &Value::Null).await.0.as_u16(), 204);
    assert_eq!(look().await, json!({ "processes": [], "missing": [] }));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Docker"]
async fn a_server_in_a_container_can_be_looked_at() {
    let boxed = Boxed::new(1).await;
    // The image has Perl, but no program that serves files.
    let server = "use IO::Socket::INET; $s=IO::Socket::INET->new(Listen=>5,LocalAddr=>\"127.0.0.1:3000\"); \
                  while($c=$s->accept){while(<$c>){last if length($_)<3} \
                  print $c \"HTTP/1.0 200 OK\\r\\n\\r\\nfrom the box\"; close $c}";
    boxed.run(&format!("shell perl -e '{server}' >/dev/null 2>&1 &")).await;
    let list = running(&boxed.client, "", |list| list["processes"][0]["ports"][0]["port"] == 3000).await;
    let one = &list["processes"][0];
    let wanted = json!({ "workspace": one["workspace"], "process": one["id"], "port": 3000 });
    let shown = Shown::enter(&boxed.client.post("/v1/previews", &wanted).await).await;
    assert_eq!(shown.get("/").await.text().await.unwrap(), "from the box");
}
