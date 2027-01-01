//! What bots and workers need from the user.

use std::collections::{BTreeMap, BTreeSet};

use crate::support::{User, World, said};
use huxflux_access::{NewBot, Person, Rights, Writers, add_bot, add_link};
use huxflux_agents::{NewAgent, NewMessage, answer_talk, create_agent, dismiss_mention, send_message};
use huxflux_attention::Kind;
use huxflux_kernel::{AgentId, ConnectionId, EntryId};
use huxflux_policy::{Attempted, Caller};
use huxflux_profiles::Access;
use huxflux_protocol::{Outcome, TURN_ENTRY, Tag, TurnEntry};
use serde_json::json;

async fn bot(world: &World) -> ConnectionId {
    let rights = Rights {
        repositories: BTreeSet::new(),
        machines: BTreeSet::from([world.machine]),
        harnesses: BTreeSet::from(["claude".into()]),
        access: Access::default(),
        workers: 1,
        tokens: 100,
        projects: false,
        answers_permissions: false,
        callbacks: BTreeSet::new(),
    };
    let bot = NewBot {
        code: "helper".into(),
        name: "Helper".into(),
        description: String::new(),
        picture: None,
        writers: Writers::Me {},
    };
    let add = world.run(move |tx| {
        let me = Person { id: "me".into(), name: "Me".into() };
        let link = add_link(tx, User, "Northwind", me)?;
        add_bot(tx, User, link, bot, rights)
    });
    add.await.0
}

async fn say(world: &World, caller: Caller, agent: AgentId, text: &str, tags: Vec<Tag>) -> EntryId {
    let new = NewMessage { text: text.into(), tags, ..NewMessage::default() };
    world.run(move |tx| send_message(tx, caller, agent, new)).await
}

async fn worker_of(world: &mut World, bot: ConnectionId) -> AgentId {
    let new = NewAgent {
        name: Some("ann".into()),
        message: Some(said("go")),
        harness: "claude".into(),
        machine: world.machine,
        repository: None,
        base: None,
        direct: false,
        project: None,
        access: None,
        settings: BTreeMap::new(),
    };
    let made = world.run(move |tx| create_agent(tx, Caller::Outside(bot), new)).await;
    let Attempted::Done(agent) = made else { panic!() };
    world.prepare().await;
    agent
}

#[tokio::test]
async fn a_bot_and_a_worker_that_wrote_a_lot_wait_for_the_user() {
    let mut world = World::new().await;
    let bot = bot(&world).await;
    let agent = worker_of(&mut world, bot).await;
    for _ in 0..9 {
        say(&world, Caller::Outside(bot), agent, "more", vec![]).await;
    }
    assert_eq!(world.needs().await, []);
    let held = say(&world, Caller::Outside(bot), agent, "even more", vec![]).await;
    let needs = world.needs().await;
    assert_eq!((needs.len(), needs[0].kind, needs[0].title.as_str()), (1, Kind::Talk, "ann"));
    assert!(needs[0].text.starts_with("Helper (bot, Northwind) and the worker"), "{}", needs[0].text);
    assert_eq!(needs[0].key, format!("talk:{held}"));
    world.run(move |tx| answer_talk(tx, User, agent, true)).await;
    assert_eq!(world.needs().await, []);
}

#[tokio::test]
async fn a_message_to_the_user_waits_until_it_is_answered_or_left() {
    let mut world = World::new().await;
    let bot = bot(&world).await;
    let agent = worker_of(&mut world, bot).await;
    let mentions = async |world: &World| -> Vec<_> {
        world.needs().await.into_iter().filter(|need| need.kind == Kind::Mention).collect()
    };
    let asked = say(&world, Caller::Outside(bot), agent, "Ship it?", vec![Tag::User {}]).await;
    let need = mentions(&world).await.remove(0);
    assert_eq!(need.text, "Helper (bot, Northwind): Ship it?");
    assert_eq!(need.key, format!("mention:{asked}"));
    assert_eq!(need.answers[0].body, Some(json!({ "tags": [{ "kind": "bot", "bot": bot }] })));
    say(&world, User, agent, "Yes", vec![Tag::Bot { bot }]).await;
    assert_eq!(mentions(&world).await, []);

    let turn = world.started().await;
    let content = json!({ "text": "@you which color?" });
    let entry = TurnEntry { turn, id: EntryId::generate(), kind: "text".into(), content };
    let id = entry.id;
    world.runner.say(TURN_ENTRY, &entry).await;
    world.end(turn, Outcome::Finished).await;
    let need = mentions(&world).await.remove(0);
    assert_eq!((need.title.as_str(), need.text.as_str()), ("ann", "@you which color?"));
    assert!(need.answers[0].body == Some(json!({})), "the worker gets the answer");
    world.run(move |tx| dismiss_mention(tx, User, id)).await;
    assert_eq!(mentions(&world).await, []);
}
