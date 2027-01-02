use std::time::Duration;

use huxflux_harness::{Message, Output, Start};
use huxflux_protocol::ItemKind;
use serde_json::json;

use crate::session::{Talk, in_folder, start, talk};

const SOON: Duration = Duration::from_secs(20);

fn command(text: &str) -> Message {
    Message { command: true, ..Message::from(text) }
}

fn names(talk: &Talk) -> Vec<String> {
    talk.session.commands().unwrap().into_iter().map(|command| command.name).collect()
}

async fn listed(talk: &mut Talk) {
    let output = talk.next().await;
    assert!(matches!(output, Output::Commands), "{output:?}");
}

#[tokio::test]
async fn an_agent_lists_its_commands_and_changes_them() {
    let mut talk = talk("commands").await;
    assert_eq!(talk.session.runs("/review all", SOON).await, Some(true));
    assert_eq!(talk.session.runs("/logout", SOON).await, Some(false), "it does harm here");
    listed(&mut talk).await;
    assert_eq!(names(&talk), ["review", "compact"]);
    talk.session.prompt("commands compact").await.unwrap();
    listed(&mut talk).await;
    assert_eq!(talk.session.runs("/review", SOON).await, Some(false));
    assert_eq!(names(&talk), ["compact"]);
}

/// The entries of a compaction, as they change.
async fn compactions(talk: &mut Talk, message: impl Into<Message>) -> Vec<serde_json::Value> {
    talk.session.prompt(message).await.unwrap();
    let mut all = Vec::new();
    loop {
        match talk.next().await {
            Output::Entry { kind: ItemKind::Compaction, content, .. } => all.push(content),
            Output::Ended(_) => return all,
            _ => {}
        }
    }
}

#[tokio::test]
async fn a_shorter_conversation_says_who_wanted_it_and_what_it_saved() {
    let mut talk = talk("").await;
    assert_eq!(compactions(&mut talk, "used 900 1000").await, [json!(null); 0]);
    let all = compactions(&mut talk, "say a\ncompact completed 50 1000\nsay b\nused 70 1000").await;
    let expected =
        json!({ "started_by": "harness", "status": "completed", "tokens_before": 900, "tokens_after": 50 });
    assert_eq!((all.len(), &all[0]["status"], all.last()), (3, &json!("in_progress"), Some(&expected)));

    let all = compactions(&mut talk, command("/compact failed No model")).await;
    let expected =
        json!({ "started_by": "user", "status": "failed", "tokens_before": 70, "error": "No model" });
    assert_eq!(all.last(), Some(&expected));
}

#[tokio::test]
async fn commands_are_known_when_a_conversation_continues() {
    for quirks in ["commands", "commands,no-resume,load"] {
        let options = Start { session: Some("ses-1".into()), ..in_folder(&std::env::temp_dir()) };
        let talk = start(quirks, options).await.unwrap();
        assert_eq!(talk.session.runs("/compact", SOON).await, Some(true), "{quirks}");
    }
}

#[tokio::test]
async fn an_agent_without_commands_is_not_waited_for_long() {
    let talk = talk("").await;
    assert_eq!(talk.session.runs("/review", Duration::ZERO).await, None);
    assert_eq!(talk.session.commands(), None);
}

#[tokio::test]
async fn only_a_command_runs() {
    let mut talk = talk("commands").await;
    listed(&mut talk).await;
    talk.session.prompt(command("  /review all of it")).await.unwrap();
    assert_eq!(talk.rest().await.0, "ran /review all of it");
    assert_eq!(talk.finish("/review all of it").await, "read /review all of it");
    let early = Message { before: "earlier".into(), ..command("/review") };
    assert_eq!(talk.session.prompt(early).await.unwrap_err().code(), "command_too_early");
    assert_eq!(talk.finish("say on").await, "on", "the refused one left nothing behind");
}

#[tokio::test]
async fn a_broken_list_changes_nothing() {
    let mut talk = talk("").await;
    let update =
        json!({ "sessionUpdate": "available_commands_update", "availableCommands": [{ "name": "x" }] });
    let wrong = json!({ "sessionUpdate": "available_commands_update", "availableCommands": 5 });
    assert_eq!(talk.finish(&format!("update {wrong}\nsay done")).await, "done");
    assert_eq!(talk.session.commands(), None);
    talk.session.prompt(format!("update {update}").as_str()).await.unwrap();
    listed(&mut talk).await;
    assert_eq!(names(&talk), ["x"]);
}
