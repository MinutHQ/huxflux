//! Chats from a terminal go on here, with a real repository and the real program.
#![cfg(target_os = "linux")]

use std::path::Path;

use huxflux_testkit::{
    Client,
    fake_agent::{ARGUMENTS, SWITCH},
    fake_saved::{SAVED, saved, words},
};
use serde_json::{Value, json};
use tokio::fs;

use crate::support::{Computer, git, machine, say, transcript, until, write_settings};

/// A repository on a branch with work that isn't on the main one.
async fn work(folder: &Path) {
    fs::create_dir_all(folder).await.unwrap();
    git(folder, &["init", "--quiet", "--initial-branch", "main"]).await;
    git(folder, &["commit", "--quiet", "--allow-empty", "--message", "begin"]).await;
    git(folder, &["remote", "add", "origin", "https://example.com/me/app.git"]).await;
    git(folder, &["update-ref", "refs/remotes/origin/main", "main"]).await;
    git(folder, &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"]).await;
    git(folder, &["checkout", "--quiet", "-b", "fix"]).await;
    fs::write(folder.join("fix.txt"), "x").await.unwrap();
    git(folder, &["add", "."]).await;
    git(folder, &["commit", "--quiet", "--message", "fix"]).await;
}

async fn answer(client: &Client, agent: &str, text: &str) -> String {
    say(client, agent, text).await;
    loop {
        let texts = transcript(client, agent).await;
        let asked = texts.iter().position(|(_, said)| said == text);
        if let Some((_, said)) =
            asked.and_then(|at| texts[at..].iter().find(|(kind, said)| kind == "text" && !said.is_empty()))
        {
            return said.clone();
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_from_a_terminal_goes_on_here() {
    let computer = Computer::new().await;
    let folder = computer.home.path().join("code/app");
    work(&folder).await;
    let (place, file) = (folder.to_str().unwrap(), computer.home.path().join("saved.json"));
    let said = [words("user", "1", "Fix the login"), words("agent", "2", "It was a typo")];
    let chats = [saved("ses-1", place, "Login", &said), saved("ses-9", place, "", &said)];
    fs::write(&file, serde_json::to_vec(&chats).unwrap()).await.unwrap();
    let fake = json!({
        "name": "fake", "title": "Fake", "arguments": ARGUMENTS, "environment": { SWITCH: "", SAVED: file },
        "program": std::env::current_exe().unwrap(), "needs": {},
    });
    write_settings(computer.home.path(), &json!({ "harnesses": [fake] })).await;
    let _hub = computer.start(&["hub"]).await;
    let _runner = computer.start(&["runner"]).await;
    let client = computer.client().await;
    let machine = machine(&client).await;

    let path = format!("/v1/machines/{machine}/chats?harness=fake");
    let list = until(&client, &path, |found| found["chats"].is_array()).await;
    let first = &list["chats"][0];
    assert_eq!(
        (&first["title"], &first["can_stay"], &first["agent"]),
        (&json!("Login"), &json!(true), &json!(null))
    );
    assert_eq!(first["repository"]["line"], "fix");
    let pick = |chat: &Value, stay: bool| {
        let mut chat = chat.clone();
        chat["stay"] = json!(stay);
        chat
    };
    let chats = [pick(first, true), pick(&list["chats"][1], false)];
    let new = json!({ "machine": machine, "harness": "fake", "chats": chats });
    for _ in 0..2 {
        client.post("/v1/import/chats", &new).await;
    }
    let all_done = |all: &Value| all.as_array().unwrap().iter().all(|chat| chat["state"] == "done");
    let done = until(&client, "/v1/import/chats", all_done).await;
    assert_eq!(done.as_array().unwrap().len(), 2);
    let (_, imports) = client.get("/v1/import/chats/imports").await;
    assert_eq!(
        (&imports[0]["id"], &imports[0]["done"], &imports[0]["waiting"]),
        (&done[0]["import"], &json!(2), &json!(0))
    );
    let (_, found) = client.get(&format!("{path}&text=LOGIN")).await;
    assert_eq!((found["chats"].as_array().unwrap().len(), &found["chats"][0]["title"]), (1, &json!("Login")));
    let agent = |session: &str| {
        let mut chats = done.as_array().unwrap().iter();
        chats.find(|chat| chat["session"] == session).unwrap()["agent"].as_str().unwrap().to_owned()
    };
    assert_eq!(client.get("/v1/agents").await.1.as_array().unwrap().len(), 2);

    let (stays, moves) = (agent("ses-1"), agent("ses-9"));
    assert_eq!(answer(&client, &stays, "folder").await, place, "where it was");
    assert_eq!(
        answer(&client, &stays, "before\nsay nothing").await,
        "nothing",
        "its harness knows all of it"
    );
    let elsewhere = answer(&client, &moves, "folder").await;
    assert!(Path::new(&elsewhere).join("fix.txt").exists(), "it has the work of the branch: {elsewhere}");
    assert_ne!(elsewhere, place);
    assert_eq!(
        git(&folder, &["branch", "--show-current"]).await.trim(),
        "fix",
        "the user's folder is left alone"
    );
    let (_, list) = client.get(&path).await;
    assert_eq!((&list["chats"][0]["agent"], &list["chats"][0]["can_stay"]), (&json!(stays), &json!(false)));
    let (_, repositories) = client.get("/v1/repositories").await;
    assert_eq!(repositories.as_array().unwrap().len(), 1);
}
