//! The plugin for Vercel Sandbox, as its real program, against a Vercel on this computer.
#![cfg(target_os = "linux")]

mod pause;
mod server;
mod whole;
mod work;

use std::{os::unix::fs::PermissionsExt, path::Path, process::Stdio, time::Duration};

use serde_json::{Value, json};
use server::{Fault, PROJECT, Server, TOKEN, now};
use tempfile::TempDir;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdin, ChildStdout, Command},
    time::timeout,
};

use crate::support::SOON;

const MARK: &str = "0123abcd";
const HOUR: i64 = 3_600_000;
const MINUTE: i64 = 60_000;
/// Longer than any start takes, but no reason to wait.
const SCRIPT: &str = "#!/bin/sh\necho \"$(cat code 2>/dev/null) $KEY $(./huxflux)\" >> ran\nexec sleep 100\n";

fn folder() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins/examples/vercel")
}

/// The plugin, asked as the hub asks it.
struct Plugin {
    server: Server,
    programs: TempDir,
    input: ChildStdin,
    output: Lines<BufReader<ChildStdout>>,
    count: u64,
    _child: Child,
}

impl Plugin {
    async fn new() -> Self {
        Self::with(TOKEN).await
    }

    async fn with(token: &str) -> Self {
        let server = Server::start().await;
        let programs = tempfile::tempdir().unwrap();
        for name in ["huxflux", "hux"] {
            let path = programs.path().join(name);
            std::fs::write(&path, format!("#!/bin/sh\necho version-1 of {name}\n")).unwrap();
        }
        let mut command = Command::new("node");
        command.arg("main.ts").arg(&server.address).current_dir(folder()).kill_on_drop(true);
        command.env("VERCEL_TOKEN", token).env("VERCEL_TEAM_ID", "team_mine");
        command.env("VERCEL_PROJECT_ID", PROJECT).stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = command.spawn().unwrap();
        let (input, output) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        let output = BufReader::new(output).lines();
        Self { server, programs, input, output, count: 0, _child: child }
    }

    async fn send(&mut self, message: &Value) {
        self.input.write_all(format!("{message}\n").as_bytes()).await.unwrap();
    }

    async fn ask(&mut self, method: &str, mut params: Value) -> Result<Value, String> {
        params["mark"] = MARK.into();
        self.count += 1;
        self.send(&json!({ "id": self.count, "method": format!("sandboxes/{method}"), "params": params }))
            .await;
        self.answer().await
    }

    async fn answer(&mut self) -> Result<Value, String> {
        let line = timeout(SOON, self.output.next_line()).await.unwrap().unwrap().unwrap();
        let mut answer: Value = serde_json::from_str(&line).unwrap();
        match answer["error"]["message"].as_str() {
            Some(message) => Err(message.to_owned()),
            None => Ok(answer["result"].take()),
        }
    }

    fn order(&self, id: &str) -> Value {
        json!({
            "id": id, "name": "Box", "image": "vercel/sandbox/universal:latest", "ends_at_ms": now() + HOUR,
            "network": ["hub.example:8443", "*.agents.example"],
            "credentials": [{ "hosts": ["api.agents.example"], "header": "x-key", "value": "s3cret" }],
            "environment": { "KEY": "set-outside" },
            "programs": self.programs.path(), "version": "1", "code": "once", "script": SCRIPT,
        })
    }

    async fn list(&mut self) -> Vec<(String, bool)> {
        let listed = self.ask("list", json!({})).await.unwrap();
        let read = |one: &Value| {
            let is_running = one["is_running"].as_bool().unwrap();
            assert_eq!(one["since_ms"].is_i64(), is_running, "{one}");
            (one["id"].as_str().unwrap().to_owned(), is_running)
        };
        listed["sandboxes"].as_array().unwrap().iter().map(read).collect()
    }

    /// What the script wrote each time it ran in the only sandbox.
    async fn ran(&self, times: usize) -> Vec<String> {
        let path = self.server.only(|one| one.file("ran"));
        let written = async {
            loop {
                let text = tokio::fs::read_to_string(&path).await.unwrap_or_default();
                if text.lines().count() >= times {
                    return text.lines().map(str::to_owned).collect();
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        timeout(SOON, written).await.unwrap()
    }
}

#[tokio::test]
async fn it_makes_one_and_starts_the_runner_in_it() {
    let mut plugin = Plugin::new().await;
    plugin.ask("start", plugin.order("one")).await.unwrap();
    assert_eq!(plugin.ran(1).await, ["once set-outside version-1 of huxflux"]);
    assert_eq!(plugin.list().await, [("one".into(), true)]);
    plugin.server.only(|one| {
        let rules = json!([{ "transform": [{ "headers": { "x-key": "s3cret" } }] }]);
        let allow = json!({ "hub.example": [], "api.agents.example": rules, "*.agents.example": [] });
        assert_eq!(one.policy, json!({ "allow": allow }));
        // The service ends it soon after the hub should have.
        assert!((HOUR + 4 * MINUTE..=HOUR + 5 * MINUTE).contains(&one.lasts), "{}", one.lasts);
        assert_eq!(one.made_with["architecture"], "amd64");
        assert_eq!(one.made_with["keepLastSnapshots"], json!({ "count": 1, "deleteEvicted": true }));
        let mode = |name: &str| std::fs::metadata(one.file(name)).unwrap().permissions().mode() & 0o777;
        assert_eq!([mode(""), mode("code"), mode("huxflux")], [0o700, 0o600, 0o755]);
        let everything = format!("{}{}", one.tags, one.made_with["env"]);
        assert!(!everything.contains("s3cret") && !everything.contains("once"), "{everything}");
    });
}

#[tokio::test]
async fn one_that_fits_already_is_left_alone() {
    let mut plugin = Plugin::new().await;
    plugin.ask("start", plugin.order("one")).await.unwrap();
    plugin.server.asked();
    let again = Value::Null;
    let mut order = plugin.order("one");
    order["code"] = again;
    plugin.ask("start", order).await.unwrap();
    assert_eq!(plugin.server.asked().len(), 1, "only a look");
    assert_eq!(plugin.ran(1).await.len(), 1);
}

#[tokio::test]
async fn new_limits_and_a_later_end_reach_one_that_runs() {
    let mut plugin = Plugin::new().await;
    plugin.ask("start", plugin.order("one")).await.unwrap();
    let mut order = plugin.order("one");
    order["code"] = Value::Null;
    order["network"] = json!(["hub.example"]);
    order["ends_at_ms"] = (now() + 3 * HOUR).into();
    plugin.ask("start", order.clone()).await.unwrap();
    plugin.server.only(|one| {
        assert_eq!(one.session, 1, "it kept running");
        // The credential's host isn't open any more, so the credential isn't there either.
        assert_eq!(one.policy, json!({ "allow": { "hub.example": [] } }));
        assert_eq!(one.next_policy, one.policy);
        let ends = one.started + one.lasts - now();
        assert!((3 * HOUR + 4 * MINUTE..=3 * HOUR + 5 * MINUTE).contains(&ends), "{ends}");
    });

    for (network, credentials, expected) in [
        (json!(null), json!([]), json!({ "mode": "allow-all" })),
        (json!([]), json!([]), json!({ "mode": "deny-all" })),
        (
            json!(null),
            json!([{ "hosts": ["*.a.example"], "header": "k", "value": "v" }]),
            json!({ "allow": { "*.a.example": [{ "transform": [{ "headers": { "k": "v" } }] }], "*": [] } }),
        ),
    ] {
        (order["network"], order["credentials"]) = (network, credentials);
        plugin.ask("start", order.clone()).await.unwrap();
        plugin.server.only(|one| assert_eq!(one.policy, expected));
    }
}

#[tokio::test]
async fn limits_that_are_changed_back_are_there_again() {
    let mut plugin = Plugin::new().await;
    let first = plugin.order("one");
    let mut second = first.clone();
    second["network"] = Value::Null;
    for order in [&first, &second, &first] {
        plugin.ask("start", order.clone()).await.unwrap();
    }
    plugin.server.only(|one| {
        assert_eq!(one.policy, one.made_with["networkPolicy"]);
        assert_eq!(one.next_policy, one.policy);
    });
}

#[tokio::test]
async fn limits_that_can_not_be_changed_end_it() {
    let mut plugin = Plugin::new().await;
    plugin.ask("start", plugin.order("one")).await.unwrap();
    let mut order = plugin.order("one");
    order["network"] = json!([]);
    plugin.server.fail("network-policy", Fault::Status(400, None));
    let problem = plugin.ask("start", order.clone()).await.unwrap_err();
    assert!(problem.contains("Something is wrong."), "{problem}");
    plugin.server.only(|one| assert_eq!(one.status, "stopped"));

    plugin.ask("start", order).await.unwrap();
    plugin
        .server
        .only(|one| assert_eq!((one.status, &one.policy), ("running", &json!({ "mode": "deny-all" }))));
}

#[tokio::test]
async fn a_stopped_one_goes_on_with_its_files_and_the_new_limits() {
    let mut plugin = Plugin::new().await;
    plugin.ask("start", plugin.order("one")).await.unwrap();
    plugin.ran(1).await;
    plugin.server.known().slow_end = 2;
    plugin.ask("stop", json!({ "id": "one" })).await.unwrap();
    assert_eq!(plugin.list().await, [("one".into(), false)]);
    plugin.ask("stop", json!({ "id": "one" })).await.unwrap();

    let mut order = plugin.order("one");
    (order["code"], order["network"]) = (Value::Null, json!(["hub.example"]));
    plugin.server.asked();
    plugin.ask("start", order).await.unwrap();
    assert_eq!(plugin.ran(2).await.len(), 2, "without a new code, its runner still starts");
    plugin.server.only(|one| {
        assert_eq!((one.session, &one.policy), (2, &json!({ "allow": { "hub.example": [] } })));
        assert!((HOUR + 4 * MINUTE..=HOUR + 5 * MINUTE).contains(&one.lasts), "{}", one.lasts);
    });
    assert!(plugin.server.asked().iter().all(|asked| !asked.starts_with("POST sandboxes")));
}

#[tokio::test]
async fn new_programs_replace_the_old_ones() {
    let mut plugin = Plugin::new().await;
    plugin.ask("start", plugin.order("one")).await.unwrap();
    plugin.ran(1).await;
    std::fs::write(plugin.programs.path().join("huxflux"), "#!/bin/sh\necho version-2 of huxflux\n").unwrap();
    plugin.ask("start", plugin.order("one")).await.unwrap();
    assert!(plugin.ran(2).await[1].ends_with("version-1 of huxflux"), "the same version isn't sent again");
    let mut order = plugin.order("one");
    order["version"] = "2".into();
    plugin.ask("start", order).await.unwrap();
    assert!(plugin.ran(3).await[2].ends_with("version-2 of huxflux"));
}

#[tokio::test]
async fn a_lost_answer_never_makes_a_second_one() {
    let mut plugin = Plugin::new().await;
    plugin.server.fail("/v3/sandboxes", Fault::Lost);
    plugin.ask("start", plugin.order("one")).await.unwrap();
    let made = |asked: &[String]| asked.iter().filter(|one| *one == "POST sandboxes").count();
    assert_eq!(made(&plugin.server.asked()), 1);
    assert_eq!(plugin.list().await.len(), 1);
    plugin.ran(1).await;

    // It isn't known whether the command runs, so the hub has to ask again.
    let part = "/cmd";
    let mut order = plugin.order("two");
    plugin.server.fail(part, Fault::Status(500, None));
    plugin.server.fail(part, Fault::Lost);
    plugin.ask("start", order.clone()).await.unwrap();
    order["id"] = "three".into();
    order["version"] = "1".into();
    plugin.server.fail("fs/write", Fault::Garbage);
    plugin.ask("start", order).await.unwrap();
    assert_eq!(made(&plugin.server.asked()), 2);
}

#[tokio::test]
async fn a_start_that_broke_off_is_finished_by_the_next() {
    for (part, fault) in [
        ("/v3/sandboxes", Fault::Status(400, None)),
        ("fs/write", Fault::Status(422, None)),
        ("/cmd", Fault::Status(410, None)),
    ] {
        let mut plugin = Plugin::new().await;
        plugin.server.fail(part, fault);
        plugin.ask("start", plugin.order("one")).await.unwrap_err();
        let mut order = plugin.order("one");
        order["code"] = Value::Null;
        plugin.ask("start", order).await.unwrap();
        assert_eq!(plugin.ran(1).await.len(), 1, "{part}");
        assert_eq!(plugin.list().await.len(), 1);
    }
}

#[tokio::test]
async fn only_what_this_hub_made_is_listed_and_all_of_it() {
    let mut plugin = Plugin::new().await;
    for id in ["a", "b", "c", "d", "e"] {
        plugin.ask("start", plugin.order(id)).await.unwrap();
    }
    let taken = plugin.server.known().sandboxes.remove(&format!("huxflux-{MARK}-e")).unwrap();
    plugin.server.known().sandboxes.insert("huxflux-ffff-e".into(), taken);
    plugin.server.asked();
    let ids: Vec<_> = plugin.list().await.into_iter().map(|(id, _)| id).collect();
    assert_eq!(ids, ["a", "b", "c", "d"]);
    assert_eq!(plugin.server.asked().len(), 2);

    // Half a list would look as if the rest was gone.
    plugin.server.fail("nothing-yet", Fault::Garbage);
    for _ in 0..4 {
        plugin.server.fail("/v2/sandboxes", Fault::Status(503, None));
    }
    let problem = plugin.ask("list", json!({})).await.unwrap_err();
    assert!(problem.contains("Something is wrong."), "{problem}");
    plugin.server.fail("/v2/sandboxes", Fault::Garbage);
    assert!(plugin.ask("list", json!({})).await.unwrap_err().contains("can't be read"));
}

#[tokio::test]
async fn removing_is_done_even_if_nobody_hears_of_it() {
    let mut plugin = Plugin::new().await;
    plugin.ask("start", plugin.order("one")).await.unwrap();
    plugin.server.fail("huxflux-", Fault::Lost);
    plugin.ask("remove", json!({ "id": "one" })).await.unwrap();
    assert_eq!(plugin.list().await, []);
    plugin.ask("remove", json!({ "id": "one" })).await.unwrap();
    plugin.ask("stop", json!({ "id": "one" })).await.unwrap();
    // Its machine can also vanish without us.
    plugin.ask("start", plugin.order("one")).await.unwrap();
    plugin.server.only(|one| one.status = "failed");
    assert_eq!(plugin.list().await, [("one".into(), false)]);
    plugin.ask("start", plugin.order("one")).await.unwrap();
    assert_eq!(plugin.list().await, [("one".into(), true)]);
}

#[tokio::test]
async fn it_waits_as_long_as_it_is_told_but_not_for_ever() {
    let mut plugin = Plugin::new().await;
    plugin.server.fail("/v2/sandboxes", Fault::Status(429, Some("1")));
    let before = tokio::time::Instant::now();
    plugin.ask("check", json!({})).await.unwrap();
    assert!(before.elapsed() >= Duration::from_secs(1));
    assert_eq!(plugin.server.asked().len(), 2);

    plugin.server.fail("/v2/sandboxes", Fault::Status(429, Some("600")));
    plugin.ask("check", json!({})).await.unwrap_err();
    assert_eq!(plugin.server.asked().len(), 1);
}

#[tokio::test]
async fn it_says_what_the_user_can_do_and_never_the_token() {
    let mut plugin = Plugin::with("wrong-token").await;
    let problem = plugin.ask("check", json!({})).await.unwrap_err();
    assert!(problem.contains("may not use this team or project"), "{problem}");
    assert!(!problem.contains("wrong-token"));
    assert_eq!(plugin.server.asked().len(), 1);

    let mut plugin = Plugin::new().await;
    plugin.server.fail("/v2/sandboxes", Fault::Status(402, None));
    assert!(plugin.ask("check", json!({})).await.unwrap_err().contains("bill"));
}

#[tokio::test]
async fn an_id_can_not_point_elsewhere() {
    let mut plugin = Plugin::new().await;
    for id in ["", "../x", "a/b", "a b", "a?x"] {
        for method in ["stop", "remove", "start"] {
            let mut order = plugin.order("one");
            order["id"] = id.into();
            plugin.ask(method, order).await.unwrap_err();
        }
    }
    assert_eq!(plugin.server.asked().len(), 0);
}

#[tokio::test]
async fn a_cancelled_request_ends_at_once() {
    let mut plugin = Plugin::new().await;
    plugin.server.fail("/v2/sandboxes", Fault::Status(429, Some("9")));
    plugin.send(&json!({ "id": 7, "method": "sandboxes/check", "params": {} })).await;
    let asked = async {
        while plugin.server.known().requests.is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, asked).await.unwrap();
    let before = tokio::time::Instant::now();
    plugin.send(&json!({ "method": "cancel", "params": { "id": 7 } })).await;
    plugin.answer().await.unwrap_err();
    assert!(before.elapsed() < Duration::from_secs(5));
    assert_eq!(plugin.server.asked().len(), 1);
}
