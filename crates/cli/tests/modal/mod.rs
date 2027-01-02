//! The plugin for Modal, as its real program with Modal's own package, against a Modal on this computer.
//! Its packages come with `npm ci --ignore-scripts --omit=optional` in its folder.
#![cfg(target_os = "linux")]

mod files;
mod whole;

use std::{path::Path, process::Stdio, time::Duration};

use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdin, ChildStdout, Command},
    time::timeout,
};

use crate::support::SOON;

const HOUR: i64 = 3_600_000;
const SCRIPT: &str = "echo \"$(cat code) $KEY [$HUXFLUX_CODE]\" >> ran\nexec sleep 100\n";
const UNAVAILABLE: u32 = 14;

fn folder() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins/examples/modal")
}

fn now() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
    i64::try_from(since.as_millis()).unwrap()
}

async fn line(output: &mut Lines<BufReader<ChildStdout>>) -> Value {
    let line = timeout(SOON, output.next_line()).await.unwrap().unwrap().expect("it still runs");
    serde_json::from_str(&line).unwrap()
}

/// Ends with everything in it when it is dropped.
struct Server {
    address: String,
    control: String,
    images: TempDir,
    _homes: TempDir,
    _child: Child,
}

impl Server {
    async fn start() -> Self {
        let (images, homes) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut command = Command::new("node");
        command.arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/modal/server.mjs"));
        command.args([folder().as_path(), images.path(), &homes.path().join("all")]);
        std::fs::create_dir(homes.path().join("all")).unwrap();
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap()).lines();
        let about = line(&mut output).await;
        let text = |name: &str| about[name].as_str().unwrap().to_owned();
        Self { address: text("address"), control: text("control"), images, _homes: homes, _child: child }
    }

    /// An image with these programs.
    fn image(&self, name: &str, programs: &[(&str, &str)]) {
        use std::os::unix::fs::PermissionsExt;
        let folder = self.images.path().join(name);
        std::fs::create_dir(&folder).unwrap();
        for (name, text) in programs {
            std::fs::write(folder.join(name), text).unwrap();
            std::fs::set_permissions(folder.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    async fn change(&self, change: Value) -> Value {
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        http.post(&self.control).json(&change).send().await.unwrap().json().await.unwrap()
    }

    async fn state(&self) -> Value {
        let state = self.change(json!({})).await;
        assert_eq!(state["router"], 0, "nothing goes to hosts that aren't in the manifest");
        state
    }

    /// The requests since the last call.
    async fn asked(&self) -> Vec<String> {
        let state = self.state().await;
        self.change(json!({ "requests": [] })).await;
        serde_json::from_value(state["requests"].clone()).unwrap()
    }

    async fn fail(&self, call: &str, kind: &str, code: u32, times: usize) {
        let fault = json!({ "call": call, "kind": kind, "code": code });
        self.change(json!({ "faults": vec![fault; times] })).await;
    }

    async fn sandboxes(&self) -> Vec<Value> {
        self.state().await["sandboxes"].as_array().unwrap().clone()
    }
}

/// The plugin, asked as the hub asks it.
struct Plugin {
    server: Server,
    input: ChildStdin,
    output: Lines<BufReader<ChildStdout>>,
    count: u64,
    _child: Child,
}

impl Plugin {
    async fn new() -> Self {
        Self::with("as-secret").await
    }

    async fn with(secret: &str) -> Self {
        let server = Server::start().await;
        let version = "#!/bin/sh\necho huxflux 1\n";
        server.image("box_1", &[("huxflux", version), ("hux", version)]);
        let mut command = Command::new("node");
        command.arg("main.ts").arg(&server.address).current_dir(folder()).kill_on_drop(true);
        command.env("MODAL_TOKEN_ID", "ak-mine").env("MODAL_TOKEN_SECRET", secret);
        // Should it ever ask the real service, it gets nowhere.
        command.env("https_proxy", "http://127.0.0.1:9").env("no_proxy", "127.0.0.1");
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (input, output) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        Self { server, input, output: BufReader::new(output).lines(), count: 0, _child: child }
    }

    async fn send(&mut self, message: &Value) {
        self.input.write_all(format!("{message}\n").as_bytes()).await.unwrap();
    }

    async fn ask(&mut self, method: &str, mut params: Value) -> Result<Value, String> {
        params["mark"] = "0123abcd".into();
        self.count += 1;
        self.send(&json!({ "id": self.count, "method": format!("sandboxes/{method}"), "params": params }))
            .await;
        let mut answer = line(&mut self.output).await;
        assert_eq!(answer["id"], self.count);
        match answer["error"]["message"].as_str() {
            Some(message) => Err(match answer["error"]["data"]["kind"].as_str() {
                Some(kind) => format!("{kind}: {message}"),
                None => message.to_owned(),
            }),
            None => Ok(answer["result"].take()),
        }
    }

    async fn ids(&mut self) -> Vec<String> {
        let listed = self.ask("list", json!({})).await.unwrap();
        let read = |one: &Value| {
            assert!(one["is_running"] == true && one["since_ms"].is_i64(), "{one}");
            one["id"].as_str().unwrap().to_owned()
        };
        listed["sandboxes"].as_array().unwrap().iter().map(read).collect()
    }
}

fn order(id: &str) -> Value {
    json!({
        "id": id, "name": "Box", "image": "box:1", "ends_at_ms": now() + HOUR,
        "network": ["hub.example:443", "*.agents.example", "10.0.0.1:99"],
        "credentials": [{ "hosts": ["api.agents.example"], "header": "x-key", "value": "s3$cret" }],
        "environment": { "KEY": "set-outside" },
        "programs": "/nowhere", "version": "1", "code": "once", "script": SCRIPT,
    })
}

fn without_code(mut order: Value) -> Value {
    order["code"] = Value::Null;
    order
}

/// What opens which place, in order.
fn routes(sandbox: &Value) -> Vec<String> {
    let read = |route: &Value| {
        let (kind, about) = route.as_object().unwrap().iter().next().unwrap();
        let places = [&about["domains"], &about["cidrs"]].into_iter().find_map(Value::as_array);
        let blocks = if about["redirect"]["block"].is_object() { "blocked" } else { "" };
        format!("{kind} {}", places.map_or(blocks, |places| places[0].as_str().unwrap()))
    };
    sandbox["policy"]["routes"].as_array().unwrap().iter().map(read).collect()
}

#[tokio::test]
#[ignore = "needs the plugin's packages"]
async fn it_makes_one_that_starts_the_runner() {
    let mut plugin = Plugin::new().await;
    plugin.ask("check", json!({})).await.unwrap();
    plugin.ask("start", order("one")).await.unwrap();
    assert_eq!(plugin.ids().await, ["one"]);
    let one = &plugin.server.sandboxes().await[0];
    let ran = Path::new(one["home"].as_str().unwrap()).join(".huxflux-run/ran");
    // The code is only in its file, and not in what every program inside inherits.
    assert_eq!(std::fs::read_to_string(ran).unwrap(), "once set-outside []\n");
    let expected = [
        "https api.agents.example",
        "tls hub.example",
        "ip 10.0.0.1/32",
        "tls *.agents.example",
        "any blocked",
    ];
    assert_eq!(routes(one), expected);
    let header = &one["policy"]["routes"][0]["https"]["headerReplacements"][0];
    assert_eq!(header["headers"], json!({ "x-key": "$VALUE" }));
    assert_eq!(one["secrets"][header["ephemeralSecretRef"].as_str().unwrap()]["VALUE"], "s3$cret");
    // Neither what gets in nor a label has the credential, and no label has the code.
    let seen = format!("{}{}", one["environment"], one["tags"]);
    assert!(!seen.contains("s3$cret") && !one["tags"].to_string().contains("once"), "{seen}");
    // The service ends it soon after the hub should have.
    assert!((3895..=3900).contains(&one["timeoutSecs"].as_i64().unwrap()), "{one}");
}

#[tokio::test]
#[ignore = "needs the plugin's packages"]
async fn one_that_runs_gets_new_limits_and_goes_on() {
    let mut plugin = Plugin::new().await;
    let mut order = order("one");
    plugin.ask("start", order.clone()).await.unwrap();
    order = without_code(order);
    plugin.server.asked().await;
    plugin.ask("start", order.clone()).await.unwrap();
    assert_eq!(plugin.server.asked().await, ["SandboxGetByName", "SandboxTagsGetV2"], "only a look");

    for (network, credentials, expected) in [
        (json!(["hub.example"]), json!([]), vec!["tls hub.example", "any blocked"]),
        (json!([]), json!([]), vec!["any blocked"]),
        (json!(null), json!([]), vec!["any "]),
        (
            json!(null),
            json!([{ "hosts": ["*.a.example"], "header": "k", "value": "v" }]),
            vec!["https *.a.example", "any "],
        ),
        (
            json!(["b.example"]),
            json!([{ "hosts": ["*.a.example"], "header": "k", "value": "v" }]),
            vec!["tls b.example", "any blocked"],
        ),
    ] {
        (order["network"], order["credentials"]) = (network, credentials);
        plugin.ask("start", order.clone()).await.unwrap();
        let all = plugin.server.sandboxes().await;
        assert_eq!((all.len(), routes(&all[0])), (1, expected.iter().map(ToString::to_string).collect()));
    }

    order["network"] = json!(["hub.example:8443"]);
    let problem = plugin.ask("start", order).await.unwrap_err();
    assert!(problem.contains("only port 443"), "{problem}");
}

#[tokio::test]
#[ignore = "needs the plugin's packages"]
async fn limits_that_can_not_be_changed_end_it_and_a_later_end_does_not() {
    let mut plugin = Plugin::new().await;
    let first = order("one");
    plugin.ask("start", first.clone()).await.unwrap();
    let mut later = without_code(first.clone());
    later["ends_at_ms"] = (now() + 3 * HOUR).into();
    let problem = plugin.ask("start", later).await.unwrap_err();
    assert!(problem.contains("Stop it, and start it again"), "{problem}");
    assert_eq!(plugin.ids().await, ["one"], "its work isn't lost");

    let mut stricter = without_code(first);
    stricter["network"] = json!([]);
    plugin.server.fail("SandboxSetOutboundPolicyV2", "refused", 3, 1).await;
    plugin.ask("start", stricter.clone()).await.unwrap_err();
    assert_eq!(plugin.ids().await, [""; 0]);
    // Without a way in for its runner, a new one would be worth nothing.
    let problem = plugin.ask("start", stricter).await.unwrap_err();
    assert!(problem.contains("made again"), "{problem}");
}

#[tokio::test]
#[ignore = "needs the plugin's packages"]
async fn a_new_code_replaces_one_whose_runner_never_came() {
    let mut plugin = Plugin::new().await;
    let mut order = order("one");
    plugin.ask("start", order.clone()).await.unwrap();
    plugin.server.change(json!({ "slowEnd": 3 })).await;
    order["code"] = "twice".into();
    plugin.ask("start", order).await.unwrap();
    let all = plugin.server.sandboxes().await;
    assert_eq!(all.len(), 2);
    assert!(all[0]["code"].is_i64() && all[1]["code"].is_null(), "never two at once");
}

#[tokio::test]
#[ignore = "needs the plugin's packages"]
async fn a_lost_answer_never_makes_a_second_one() {
    let mut plugin = Plugin::new().await;
    plugin.server.fail("SandboxCreateV2", "lost", 0, 1).await;
    plugin.ask("start", order("one")).await.unwrap();
    assert_eq!(plugin.server.sandboxes().await.len(), 1);

    plugin.server.fail("SandboxCreateV2", "refused", 9, 1).await;
    let problem = plugin.ask("start", order("two")).await.unwrap_err();
    assert!(problem.contains("Something is wrong."), "{problem}");
    plugin.ask("start", order("two")).await.unwrap();
    assert_eq!(plugin.ids().await, ["one", "two"]);
}

#[tokio::test]
#[ignore = "needs the plugin's packages"]
async fn an_image_that_does_not_fit_is_explained() {
    let mut plugin = Plugin::new().await;
    plugin.server.image("empty_1", &[]);
    plugin.server.image("own_1", &[("huxflux", "#!/bin/sh\necho huxflux 0\n"), ("hux", "")]);
    for (image, expected) in [
        ("", "Choose an image"),
        ("missing:1", "There is no such image"),
        ("empty:1", "doesn't have the programs"),
        ("modal:own:1", "another version of huxflux"),
    ] {
        let mut order = order("one");
        order["image"] = image.into();
        let problem = plugin.ask("start", order).await.unwrap_err();
        assert!(problem.contains(expected), "{image}: {problem}");
        assert_eq!(plugin.ids().await, [""; 0]);
    }
}

#[tokio::test]
#[ignore = "needs the plugin's packages"]
async fn all_of_this_hub_is_listed_or_nothing() {
    let mut plugin = Plugin::new().await;
    for id in ["a", "b", "c"] {
        plugin.ask("start", order(id)).await.unwrap();
    }
    assert_eq!(plugin.ids().await, ["a", "b", "c"]);
    // As if another hub on this account had made it.
    plugin.server.change(json!({ "marks": { "1": "ffff" } })).await;
    assert_eq!(plugin.ids().await, ["a", "c"]);
    plugin.server.change(json!({ "filters": false })).await;
    assert_eq!(plugin.ids().await, ["a", "c"]);
    // More tries than the client makes.
    plugin.server.fail("SandboxListPage", "refused", UNAVAILABLE, 9).await;
    let problem = plugin.ask("list", json!({})).await.unwrap_err();
    assert!(problem.contains("can't be reached"), "{problem}");
}

#[tokio::test]
#[ignore = "needs the plugin's packages"]
async fn stopping_waits_until_it_is_gone_and_can_be_repeated() {
    let mut plugin = Plugin::new().await;
    plugin.ask("start", order("one")).await.unwrap();
    plugin.server.change(json!({ "slowEnd": 2 })).await;
    plugin.server.fail("SandboxTerminateV2", "lost", 0, 1).await;
    plugin.server.asked().await;
    plugin.ask("stop", json!({ "id": "one" })).await.unwrap();
    let looks = plugin.server.asked().await.iter().filter(|call| *call == "SandboxWaitV2").count();
    assert_eq!(looks, 3);
    for method in ["stop", "remove"] {
        plugin.ask(method, json!({ "id": "one" })).await.unwrap();
    }
    assert_eq!(plugin.ids().await, [""; 0]);
}

#[tokio::test]
#[ignore = "needs the plugin's packages"]
async fn a_wrong_token_is_explained_and_never_shown() {
    let mut plugin = Plugin::with("as-wrong").await;
    let problem = plugin.ask("check", json!({})).await.unwrap_err();
    assert!(problem.contains("Create a new one") && !problem.contains("as-wrong"), "{problem}");
}

#[tokio::test]
#[ignore = "needs the plugin's packages"]
async fn an_id_can_not_point_elsewhere_and_a_cancelled_request_ends_at_once() {
    let mut plugin = Plugin::new().await;
    for id in ["", "../x", "a b"] {
        plugin.ask("stop", json!({ "id": id })).await.unwrap_err();
    }
    assert_eq!(plugin.server.asked().await, [""; 0]);

    plugin.server.fail("AppGetOrCreate", "silent", 0, 1).await;
    plugin.send(&json!({ "id": 70, "method": "sandboxes/check" })).await;
    let asked = async {
        while plugin.server.state().await["requests"].as_array().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, asked).await.unwrap();
    plugin.send(&json!({ "method": "cancel", "params": { "id": 70 } })).await;
    assert_eq!(line(&mut plugin.output).await["error"]["message"], "It was cancelled.");
}
