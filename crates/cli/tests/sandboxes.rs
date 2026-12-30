//! Agents in a real container that try to get out. Without Docker, these can't run, and `#[ignore]` says so. CI asks for
//! them by name.
#![cfg(target_os = "linux")]

use std::{
    path::{Path, PathBuf},
    process::Stdio,
};

use crate::support::{Computer, say, transcript, until, write_settings};
use huxflux_testkit::{
    Client,
    fake_agent::{ARGUMENTS, SWITCH},
};
use serde_json::{Value, json};
use tokio::{fs, process::Command};

const IMAGE: &str = "ubuntu:24.04";

struct Boxed {
    computer: Computer,
    client: Client,
    id: String,
    machine: String,
    _hub: tokio::process::Child,
}

impl Drop for Boxed {
    /// The hub is gone by then, so nobody else would.
    fn drop(&mut self) {
        let name = format!("huxflux-{}", self.id);
        #[expect(clippy::disallowed_methods, reason = "nothing can wait for a future here")]
        std::process::Command::new("docker")
            .args(["rm", "--force", &name])
            .stdout(Stdio::null())
            .status()
            .ok();
    }
}

impl Boxed {
    /// With a fake agent in it, because the image has none.
    async fn new() -> Self {
        let computer = Computer::new().await;
        let hub = computer.start(&["hub"]).await;
        let client = computer.client().await;
        let overview = client.get("/v1/sandboxes").await.1;
        assert_eq!(overview["kinds"][0]["problem"], json!(null), "without Docker, this is not a pass");
        let new = json!({ "name": "Box", "kind": "docker", "image": IMAGE });
        let id = client.post("/v1/sandboxes", &new).await["id"].as_str().unwrap().to_owned();
        let running = |all: &Value| {
            assert_eq!(all["sandboxes"][0]["problem"], json!(null));
            all["sandboxes"][0]["is_running"] == true
        };
        until(&client, "/v1/sandboxes", running).await;

        let home = computer.home.path().join("hub/sandboxes").join(&id).join("home");
        fs::copy(std::env::current_exe().unwrap(), home.join("fake")).await.unwrap();
        let fake = json!({
            "name": "fake", "title": "Fake", "program": "/home/agent/fake", "arguments": ARGUMENTS,
            "environment": { SWITCH: "" }, "needs": {},
        });
        fs::create_dir_all(home.join(".huxflux")).await.unwrap();
        write_settings(&home.join(".huxflux"), &json!({ "harnesses": [fake] })).await;
        client.post(&format!("/v1/sandboxes/{id}/stop"), &json!({})).await;
        until(&client, "/v1/sandboxes", |all| all["sandboxes"][0]["is_running"] == false).await;
        client.post(&format!("/v1/sandboxes/{id}/start"), &json!({})).await;
        let ready = |all: &Value| {
            let ways = all[0]["isolation"].as_array();
            all[0]["connected"] == true && ways.is_some_and(|ways| !ways.is_empty())
        };
        let machine = until(&client, "/v1/machines", ready).await[0]["id"].as_str().unwrap().to_owned();
        client
            .post("/v1/access", &json!({ "scope": "default", "access": { "isolation": "local_sandbox" } }))
            .await;
        Self { computer, client, id, machine, _hub: hub }
    }

    async fn run(&self, script: &str) -> String {
        let new = json!({ "name": "worker", "harness": "fake", "machine": self.machine });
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
        let name = format!("huxflux-{}", self.id);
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
    let sandbox = Boxed::new().await;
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
    let sandbox = Boxed::new().await;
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
    let sandbox = Boxed::new().await;
    let machines = sandbox.client.get("/v1/machines").await.1;
    let ways = machines[0]["isolation"].as_array().unwrap();
    let problem = |name: &str| ways.iter().find(|way| way["isolation"] == name).unwrap()["problem"].clone();
    assert_eq!(problem("local_sandbox"), json!(null));
    assert!(problem("restricted").is_string());
    let mode = "{{.HostConfig.NetworkMode}} {{.HostConfig.Privileged}}";
    assert_eq!(sandbox.inspect(mode).await, "none false");

    let folder = sandbox.computer.home.path().join("hub/sandboxes").join(&sandbox.id);
    let url = format!("http://{}/v1/sandboxes/{}", sandbox.computer.address, sandbox.id);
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
