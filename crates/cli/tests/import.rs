//! From the earlier version to here, with real worktrees and the real program.
#![cfg(target_os = "linux")]

#[expect(dead_code, reason = "the tests of the importer use the rest")]
#[path = "../../importer/tests/support/earlier.rs"]
mod earlier;

use std::{path::Path, process::Output};

use earlier::Earlier;
use huxflux_testkit::fake_agent::{ARGUMENTS, SWITCH};
use serde_json::json;
use tokio::fs;

use crate::support::{Computer, git, machine, say, transcript, until, write_settings};

fn shown(output: &Output) -> String {
    let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    text(&output.stdout)
}

async fn commit(folder: &Path, file: &str) {
    fs::write(folder.join(file), file).await.unwrap();
    git(folder, &["add", "."]).await;
    git(folder, &["commit", "--quiet", "--message", file]).await;
}

/// One conversation whose worktree is there, with work that isn't committed, and one that only has its branch.
async fn earlier_work() -> (Earlier, std::path::PathBuf) {
    let earlier = Earlier::new();
    let folder = earlier.folder.path().join("app");
    fs::create_dir(&folder).await.unwrap();
    git(&folder, &["init", "--quiet", "--initial-branch", "main"]).await;
    commit(&folder, "a.txt").await;
    earlier.repository("app", json!({ "path": folder, "branch_from": "main" }));
    for name in ["stays", "moves"] {
        let worktree = earlier.agent(name, "app", json!({ "session_id": "ses-1" }));
        git(&folder, &["worktree", "add", "--quiet", "-b", &format!("me/{name}"), &worktree]).await;
        commit(Path::new(&worktree), &format!("{name}.txt")).await;
        earlier.message(name, "user", "Do it", 1, json!({}));
        earlier.message(name, "assistant", "I did", 2, json!({}));
        if name == "stays" {
            fs::write(Path::new(&worktree).join("open.txt"), "x").await.unwrap();
        } else {
            git(&folder, &["worktree", "remove", &worktree]).await;
        }
    }
    (earlier, folder)
}

#[tokio::test(flavor = "multi_thread")]
async fn work_goes_on_where_it_was() {
    let (earlier, folder) = earlier_work().await;
    let computer = Computer::new().await;
    let fake = json!({
        "name": "claude", "title": "Fake", "arguments": ARGUMENTS, "environment": { SWITCH: "" },
        "program": std::env::current_exe().unwrap(), "needs": {},
    });
    write_settings(computer.home.path(), &json!({ "harnesses": [fake] })).await;
    let _hub = computer.start(&["hub"]).await;
    let _runner = computer.start(&["runner"]).await;
    let client = computer.client().await;
    machine(&client).await;

    let data = earlier.data();
    let from = ["import", "--from", data.to_str().unwrap()];
    let preview = shown(&computer.command(&from).output().await.unwrap());
    assert!(preview.contains("1 repositories, 2 conversations and 0 tasks, with 4 messages"), "{preview}");
    assert!(preview.contains("Run this again with --yes"), "{preview}");
    assert_eq!(client.get("/v1/agents").await.1, json!([]));
    let done = shown(&computer.command(&[&from[..], &["--yes"]].concat()).output().await.unwrap());
    assert!(done.contains("Imported so far: 1 repositories, 2 conversations"), "{done}");

    let (_, agents) = client.get("/v1/agents").await;
    let id = |name: &str| {
        let mut agents = agents.as_array().unwrap().iter();
        agents.find(|agent| agent["name"] == name).unwrap()["id"].as_str().unwrap().to_owned()
    };
    let worktree = data.join("workspaces/app/stays");
    let used = until(&client, "/v1/workspaces", |all| {
        all.as_array().unwrap().iter().any(|one| one["state"] == "ready" && one["folder"] == json!(worktree))
    });
    used.await;
    let idle = |agents: &serde_json::Value| {
        agents.as_array().unwrap().iter().all(|agent| agent["activity"] == "idle")
    };
    for name in ["stays", "moves"] {
        say(&client, &id(name), "folder\nbefore").await;
    }
    let answered = async |name: &str| loop {
        until(&client, "/v1/agents", idle).await;
        let texts = transcript(&client, &id(name)).await;
        if texts.last().is_some_and(|(kind, _)| kind == "text") && texts.len() > 3 {
            return texts.into_iter().map(|(_, text)| text).collect::<Vec<_>>();
        }
    };
    let stays = answered("stays").await;
    assert_eq!(stays[..3], ["Do it", "I did", "folder\nbefore"]);
    assert_eq!(stays[3], worktree.to_str().unwrap(), "its own session, in its own worktree");
    let moves = answered("moves").await.join("\n");
    assert!(moves.contains("I did") && moves.contains("You are in a new folder now"), "{moves}");

    let (_, workspaces) = client.get("/v1/workspaces").await;
    let new = workspaces.as_array().unwrap().iter().find(|one| one["folder"] != json!(worktree)).unwrap();
    let place = Path::new(new["folder"].as_str().unwrap());
    assert!(place.join("moves.txt").exists(), "it has the work of the earlier branch");
    assert!(git(place, &["branch", "--show-current"]).await.trim() != "me/moves");

    // Nothing of the earlier version is lost, also if the user removes its worker here.
    let workspace = workspaces.as_array().unwrap().iter().find(|one| one["folder"] == json!(worktree));
    let workspace = workspace.unwrap()["id"].as_str().unwrap();
    client.post(&format!("/v1/workspaces/{workspace}/remove"), &json!({ "discard_changes": true })).await;
    until(&client, "/v1/workspaces", |all| {
        all.as_array().unwrap().iter().all(|one| one["id"] != workspace || one["state"] == "removed")
    })
    .await;
    assert!(worktree.join("open.txt").exists());
    assert_eq!(git(&folder, &["log", "--format=%s", "-1", "me/moves"]).await.trim(), "moves.txt");
}
