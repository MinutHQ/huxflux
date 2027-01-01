//! Whose words a bot brings, and for whom they are.

use crate::support::{PROJECT, User, World, linked, mcp, permission, person, rights, work};
use huxflux_access::{Rights, Writers, change_writers};
use huxflux_agents::transcript;
use huxflux_connections::{Kind, NewRequest, State, Voice};
use huxflux_kernel::{AgentId, ConnectionId};
use huxflux_links::EXTENSION;
use huxflux_protocol::{START_TURN, StartTurn, Tag};
use huxflux_testkit::Client;
use reqwest::Method;
use serde_json::{Value, json};

fn from(id: &str) -> Value {
    json!({ "kind": "person", "id": id, "name": format!("Name of {id}") })
}

/// The answer, or the code why not.
async fn send(client: &Client, id: &str, said: &Value, more: &Value) -> Result<Value, String> {
    let mut message = json!({
        "messageId": id, "role": "ROLE_USER", "parts": [{ "text": "Hi" }], "metadata": { EXTENSION: said },
    });
    message.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    let body = json!({ "message": message, "configuration": { "returnImmediately": true } });
    let request = client.request(Method::POST, "/a2a/message:send").header("a2a-version", "1.0").json(&body);
    let answer: Value = request.send().await.unwrap().json().await.unwrap();
    match answer["error"]["details"][0]["reason"].as_str() {
        Some(reason) => Err(reason.to_owned()),
        None => Ok(answer["task"].clone()),
    }
}

async fn authors(world: &World, agent: AgentId) -> Vec<Value> {
    let entries = world.hub.read(move |connection| transcript(connection, agent, None, 50)).await;
    let authors = entries.iter().map(|entry| &entry.content["author"]).filter(|author| !author.is_null());
    authors.map(|author| json!([author["kind"], author["id"], author["through"]["name"]])).collect()
}

/// A world whose outside agent is a linked bot.
async fn with_bot(writers: Writers, more: bool) -> World {
    let mut world = World::new().await;
    let rights = Rights { answers_permissions: more, ..rights(world.machine) };
    (world.me, world.key) = linked(&world.hub, rights, writers).await;
    world
}

fn only_kim() -> Writers {
    Writers::People { people: vec![person("kim")] }
}

async fn choose(world: &World, bot: ConnectionId, writers: Writers) {
    world.run(move |tx| change_writers(tx, User, bot, writers)).await.unwrap();
}

#[tokio::test]
async fn a_bot_writes_only_for_people_the_user_chose() {
    let world = with_bot(Writers::Me {}, false).await;
    let client = world.serve().await;
    let (robin, kim) = (json!({ "from": from("robin") }), json!({ "from": from("kim") }));
    for (said, code) in [
        (json!({}), "WRITER_MISSING"),
        (json!({ "from": { "kind": "agent", "name": "Helper" } }), "WRITER_MISSING"),
        (kim.clone(), "WRITER_NOT_ALLOWED"),
        (
            json!({ "from": { "kind": "agent", "name": "Helper" }, "for": person("kim") }),
            "WRITER_NOT_ALLOWED",
        ),
        (json!({ "from": { "kind": "user" } }), "INVALID_ARGUMENTS"),
    ] {
        assert_eq!(send(&client, "m", &said, &json!({})).await, Err(code.into()), "{said}");
    }
    send(&client, "m", &robin, &json!({})).await.unwrap();

    choose(&world, world.me, only_kim()).await;
    let theirs = send(&client, "k", &kim, &json!({})).await.unwrap();
    assert_eq!(send(&client, "k", &robin, &json!({})).await, Err("KEY_REUSED".into()));
    let more = json!({ "taskId": theirs["id"] });
    send(&client, "l", &kim, &more).await.unwrap();
    choose(&world, world.me, Writers::Me {}).await;
    assert_eq!(send(&client, "k", &kim, &json!({})).await, Err("WRITER_NOT_ALLOWED".into()));
    assert_eq!(send(&client, "l", &kim, &more).await, Err("WRITER_NOT_ALLOWED".into()));
}

#[tokio::test]
async fn words_of_a_guest_show_the_guest_and_the_bot() {
    let mut world = with_bot(only_kim(), false).await;
    let client = world.serve().await;
    let agent = json!({ "kind": "agent", "name": "Robin" });
    let started =
        send(&client, "1", &json!({ "from": agent, "for": person("kim") }), &json!({})).await.unwrap();
    world.prepare().await;
    let start = world.started().await;
    let line = "[Name of kim through Helper, a bot in Northwind, not the user]";
    assert!(start.message.text.starts_with(line), "{}", start.message.text);
    let more = json!({ "taskId": started["id"] });
    send(&client, "2", &json!({ "from": from("kim") }), &more).await.unwrap();
    send(&client, "3", &json!({ "from": from("robin") }), &more).await.unwrap();
    // Words of different people are never in the same turn.
    world.finish(start.turn, "Done").await;
    let second = world.started().await;
    world.finish(second.turn, "Done").await;
    let _ = world.started().await;
    let agent = started["contextId"].as_str().unwrap().parse().unwrap();
    let (kim, robin) = (json!(["guest", "kim", "Helper"]), json!(["bot", world.me, null]));
    assert_eq!(authors(&world, agent).await, [robin, kim.clone(), kim], "the newest first");
}

#[tokio::test]
async fn a_guest_answers_nothing_even_through_a_bot_that_may() {
    let mut world = with_bot(Writers::Everyone { except: vec![] }, true).await;
    let client = world.serve().await;
    let started = send(&client, "1", &json!({ "from": from("robin") }), &json!({})).await.unwrap();
    world.prepare().await;
    let turn = world.started().await.turn;
    let question = world.asks(turn, permission()).await;
    let id = started["id"].as_str().unwrap().parse().unwrap();
    assert_eq!(world.state(id).await, State::InputRequired);

    let more = json!({ "taskId": id, "parts": [{ "text": "yes" }] });
    let named = json!({
        "taskId": id, "parts": [{ "data": { "choice": "yes" } }], "metadata": {
            "huxflux/question": question, EXTENSION: { "from": from("kim") },
        },
    });
    for (key, more) in [("2", &more), ("3", &named)] {
        let refused = send(&client, key, &json!({ "from": from("kim") }), more).await;
        assert_eq!(refused, Err("GUEST_NOT_ALLOWED".into()), "{more}");
    }
    assert_eq!(world.load(id).await.questions.len(), 1, "it is still open");
    send(&client, "4", &json!({ "from": from("robin") }), &more).await.unwrap();
}

#[tokio::test]
async fn a_guest_starts_no_tasks_or_projects() {
    let world = with_bot(only_kim(), false).await;
    let voice = |id| Voice { from: Some(person(id)), tags: vec![] };
    for id in ["kim", "robin"] {
        let task = NewRequest { kind: Kind::Task, voice: voice(id), ..work("Go") };
        let project = NewRequest { text: "Go".into(), voice: voice(id), ..PROJECT };
        for new in [task, project] {
            let expected = if id == "kim" { Err("guest_not_allowed") } else { Ok(()) };
            assert_eq!(world.ask(new).await.map(|_| ()), expected, "{id}");
        }
    }
}

#[tokio::test]
async fn a_linked_bot_cannot_write_over_mcp_where_it_says_nothing_of_the_writer() {
    let world = with_bot(Writers::Everyone { except: vec![] }, false).await;
    let client = world.serve().await;
    let arguments = json!({ "text": "Go", "voice": { "from": person("robin"), "tags": [] } });
    for arguments in [json!({ "text": "Go" }), arguments] {
        let call = json!({ "name": "start_work", "arguments": arguments });
        let (_, answer) = mcp(&client, "tools/call", call, false).await;
        assert!(answer["isError"] == true || answer["code"].is_number(), "{answer}");
    }
    let (_, mine) =
        mcp(&client, "tools/call", json!({ "name": "get_request", "arguments": {} }), false).await;
    assert_eq!(mine["structuredContent"]["requests"], json!([]), "{mine}");
}

#[tokio::test]
async fn a_key_without_a_link_stays_itself_whatever_it_says() {
    let mut world = World::new().await;
    let client = world.serve().await;
    let started = send(&client, "1", &json!({ "from": from("robin") }), &json!({})).await.unwrap();
    world.prepare().await;
    let _ = world.started().await;
    let agent = started["contextId"].as_str().unwrap().parse().unwrap();
    assert_eq!(authors(&world, agent).await, [json!(["bot", world.me, null])]);
}

#[tokio::test]
async fn what_is_only_for_the_user_starts_no_work() {
    let mut world = with_bot(Writers::Me {}, false).await;
    let client = world.serve().await;
    let said = json!({ "from": from("robin"), "tags": [{ "kind": "user" }] });
    assert_eq!(send(&client, "1", &said, &json!({})).await, Err("INVALID_TAGS".into()));
    let started = send(&client, "1", &json!({ "from": from("robin") }), &json!({})).await.unwrap();
    world.prepare().await;
    let turn = world.started().await.turn;
    world.finish(turn, "Done").await;

    let chat = json!({ "contextId": started["contextId"] });
    let told = send(&client, "2", &said, &chat).await.unwrap();
    assert_eq!(told["status"]["state"], "TASK_STATE_COMPLETED", "{told}");
    assert!(told["artifacts"].as_array().is_none_or(Vec::is_empty), "{told}");
    let last = send(&client, "3", &json!({ "from": from("robin") }), &chat).await.unwrap();
    let (_, start) = world.runner.expect::<StartTurn>(START_TURN).await;
    assert_eq!(start.message.text.matches("Hi").count(), 1, "the worker isn't told: {}", start.message.text);
    assert_eq!(last["status"]["state"], "TASK_STATE_WORKING");
}

#[tokio::test]
async fn tasks_are_for_workers_only() {
    let world = with_bot(Writers::Me {}, false).await;
    let voice = Voice { from: Some(person("robin")), tags: vec![Tag::Worker {}, Tag::User {}] };
    let task = NewRequest { kind: Kind::Task, voice: voice.clone(), ..work("Go") };
    assert_eq!(world.ask(task).await, Err("invalid_tags"));
    world.ask(NewRequest { voice, ..work("Go") }).await.unwrap();
}
