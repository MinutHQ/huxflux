use std::time::Duration;

use huxflux_harness::{Message, Output, Start};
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
