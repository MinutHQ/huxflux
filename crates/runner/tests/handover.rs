use std::collections::BTreeMap;

use crate::{
    files::{send, upload, with_files_and},
    support::fake,
};
use huxflux_agents::{Delivery, change_harness, switch_cost};
use huxflux_policy::Caller;
use tokio::fs;

#[tokio::test]
async fn another_agent_reads_the_whole_conversation_and_can_open_the_rest() {
    let (machine, _) = with_files_and("", 0, |setup| {
        let other = serde_json::to_string(&[fake("other", "")]).unwrap();
        setup.harnesses.add(&other).unwrap();
    })
    .await;
    let agent = machine.agent().await;
    let note = upload(&machine, b"one").await;
    let call = r#"update {"sessionUpdate":"tool_call","toolCallId":"1","title":"Count","content":[{"type":"content","content":{"type":"text","text":"41 lines"}}]}"#;
    let first = format!("say  Hello.\n{call}\nused 1200");
    send(&machine, agent, &first, &[(note, "a note.txt")], Delivery::NextTurn).await;
    machine.outcome(agent).await;
    let cost = machine.hub.read(move |connection| switch_cost(connection, agent, None)).await;
    assert_eq!(cost.tokens, Some(1200));

    let store = machine.hub.store.clone();
    let switch = async |harness: &'static str| {
        let change = move |tx: &mut huxflux_store::Tx<'_>| {
            change_harness(tx, Caller::User, agent, harness, BTreeMap::new())
        };
        store.write(change).await
    };
    switch("other").await.unwrap();
    machine.say(agent, "before").await;
    assert_eq!(machine.outcome(agent).await, ("finished".into(), None));
    let read = machine.texts(agent).await.pop().unwrap();
    let (header, conversation) = read.split_once("\n\n").unwrap();
    let file = first + "\n(file: ";
    assert!(conversation.starts_with(&format!("User:\n{file}")), "{conversation}");
    assert!(conversation.ends_with("Agent:\n Hello.\n\n[1] Count"), "{conversation}");
    let log = header.split_once("is in ").unwrap().1.split_once(", next to").unwrap().0;
    assert!(fs::read_to_string(log).await.unwrap().ends_with("[1] Count\n41 lines"));
    let name = conversation.split_once("(file: ").unwrap().1.split_once(')').unwrap().0;
    let attached = std::path::Path::new(log).with_file_name(name);
    assert_eq!(fs::read(&attached).await.unwrap(), b"one");

    switch("fake").await.unwrap();
    machine.say(agent, "before").await;
    machine.outcome(agent).await;
    let read = machine.texts(agent).await.pop().unwrap();
    assert!(read.contains("User:\nbefore\n\nAgent:\nEarlier in this conversation"), "{read}");
    machine.say(agent, "before").await;
    machine.outcome(agent).await;
    assert_eq!(machine.texts(agent).await.pop().unwrap(), "", "it has seen everything");
}
