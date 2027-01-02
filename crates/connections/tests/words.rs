//! What the user and a worker write to a bot in a chat that it began, which only ever calls in.

use crate::support::{User, World, form, rights, work};
use huxflux_access::{Rights, mute_connection};
use huxflux_agents::{NewMessage, open_mentions, send_message, transcript};
use huxflux_connections::{Kind, NewRequest, State, stop_request};
use huxflux_kernel::{AgentId, OutsideRequestId};
use huxflux_protocol::{Outcome, Tag};
use reqwest::Method;
use serde_json::{Value, json};

impl World {
    async fn user_writes(&self, agent: AgentId, text: &str) {
        let tags = vec![Tag::Bot { bot: self.me }];
        let new = NewMessage { text: text.into(), tags, ..NewMessage::default() };
        self.run(move |tx| send_message(tx, User, agent, new)).await.unwrap();
        self.catch_up().await;
    }

    async fn agent_of(&self, id: OutsideRequestId) -> AgentId {
        self.load(id).await.request.agent
    }

    async fn asked(&self, id: OutsideRequestId) -> Vec<String> {
        self.load(id).await.questions.into_iter().map(|one| one.text).collect()
    }

    async fn last_said(&self, agent: AgentId) -> Value {
        let entries = self.hub.read(move |connection| transcript(connection, agent, None, 1)).await;
        entries[0].content.clone()
    }

    /// Over A2A, as a bot without anything special does it.
    async fn a2a(&self, method: Method, path: &str, body: Value) -> Value {
        let request =
            self.serve().await.request(method, &format!("/a2a/{path}")).header("a2a-version", "1.0");
        let request = if body.is_null() { request } else { request.json(&body) };
        request.send().await.unwrap().error_for_status().unwrap().json().await.unwrap()
    }

    async fn answers(&self, id: OutsideRequestId, text: &str) -> Value {
        let message =
            json!({ "messageId": text, "role": "ROLE_USER", "taskId": id, "parts": [{ "text": text }] });
        let body = json!({ "message": message, "configuration": { "returnImmediately": true } });
        self.a2a(Method::POST, "message:send", body).await["task"].clone()
    }
}

#[tokio::test]
async fn words_of_the_user_reach_the_work_that_runs() {
    let mut world = World::new().await;
    world.catch_up().await;
    let (id, turn) = world.working("Go").await;
    let agent = world.agent_of(id).await;
    world.user_writes(agent, "Which color?").await;
    assert_eq!(world.asked(id).await, ["The user writes to you: Which color?"]);
    world.finish(turn, "Painted.").await;
    world.catch_up().await;
    assert_eq!(world.state(id).await, State::InputRequired, "it stays open for the answer");
    assert_eq!(world.news().await[..2], ["request.changed", "request.needs_input"]);

    let task = world.answers(id, "Blue").await;
    assert_eq!(task["status"]["state"], "TASK_STATE_COMPLETED");
    assert_eq!(task["artifacts"][0]["parts"][0]["text"], "Painted.", "and then it learns the result");
    let said = world.last_said(agent).await;
    assert_eq!((&said["text"], &said["author"]["kind"]), (&json!("Blue"), &json!("bot")));
}

#[tokio::test]
async fn words_after_the_end_are_a_new_task_in_the_same_chat() {
    let mut world = World::new().await;
    world.catch_up().await;
    let (first, turn) = world.working("Go").await;
    world.finish(turn, "Painted.").await;
    world.catch_up().await;
    let agent = world.agent_of(first).await;
    world.user_writes(agent, "Which color?").await;
    world.catch_up().await;
    assert_eq!(world.news().await.last().unwrap(), "request.needs_input");

    let list = format!("tasks?contextId={agent}&status=TASK_STATE_INPUT_REQUIRED");
    let found = world.a2a(Method::GET, &list, Value::Null).await;
    assert_eq!(found["totalSize"], 1, "{found}");
    assert_eq!(
        found["tasks"][0]["status"]["message"]["parts"][0]["text"],
        "The user writes to you: Which color?"
    );
    let id: OutsideRequestId = found["tasks"][0]["id"].as_str().unwrap().parse().unwrap();
    assert_ne!(id, first, "the one that has ended stays as it is");
    assert_eq!(world.answers(id, "Blue").await["status"]["state"], "TASK_STATE_COMPLETED");
    assert_eq!(world.last_said(agent).await["text"], "Blue");
    world.catch_up().await;
    let found = world.a2a(Method::GET, &format!("tasks?contextId={agent}"), Value::Null).await;
    assert_eq!(found["totalSize"], 2, "nothing more begins");
}

#[tokio::test]
async fn a_worker_asks_and_goes_on_with_the_answer() {
    let mut world = World::new().await;
    world.catch_up().await;
    let (id, turn) = world.working("Go").await;
    let me = world.me;
    let name = world.hub.read(move |connection| huxflux_access::connection_name(connection, me)).await;
    let ask = format!("@{name}, which color?");
    world.finish(turn, &ask).await;
    world.catch_up().await;
    assert_eq!(world.asked(id).await, [format!("The agent writes to you: {ask}")]);
    assert_eq!(world.answers(id, "Blue").await["status"]["state"], "TASK_STATE_WORKING");
    let next = world.started().await;
    assert_eq!(next.message.text, format!("[{name}, a bot, not the user]\n> Blue"));
    world.finish(next.turn, "Painted it blue.").await;
    assert_eq!(world.load(id).await.result.as_deref(), Some("Painted it blue."));
}

#[tokio::test]
async fn a_form_in_the_turn_of_the_user_is_not_for_the_bot() {
    let mut world = World::new().await;
    world.catch_up().await;
    let (first, turn) = world.working("Go").await;
    world.finish(turn, "Done.").await;
    world.catch_up().await;
    let agent = world.agent_of(first).await;
    let new = NewMessage {
        text: "Paint".into(),
        tags: vec![Tag::Worker {}, Tag::Bot { bot: world.me }],
        ..NewMessage::default()
    };
    world.run(move |tx| send_message(tx, User, agent, new)).await.unwrap();
    world.catch_up().await;
    let turn = world.started().await.turn;
    world.asks(turn, form("Which one?")).await;
    let all = world.a2a(Method::GET, &format!("tasks?contextId={agent}"), Value::Null).await;
    let id = all["tasks"][0]["id"].as_str().unwrap().parse().unwrap();
    assert_eq!(world.asked(id).await, ["The user writes to you: Paint"]);
}

#[tokio::test]
async fn a_bot_can_show_something_to_the_user() {
    let mut world = World::new().await;
    let (id, _) = world.working("Go").await;
    world.answers(id, "Is blue fine, @user?").await;
    let mentions = world.hub.read(open_mentions).await;
    assert_eq!((mentions.len(), mentions[0].can_answer), (1, true));
}

#[tokio::test]
async fn words_end_with_the_work_that_is_stopped() {
    let mut world = World::new().await;
    world.catch_up().await;
    let (id, turn) = world.working("Go").await;
    let agent = world.agent_of(id).await;
    world.user_writes(agent, "Which color?").await;
    let me = world.me;
    world.run(move |tx| stop_request(tx, me, id)).await.unwrap();
    world.end(turn, Outcome::Stopped).await;
    world.catch_up().await;
    assert_eq!(world.state(id).await, State::Cancelled);
    let all = world.a2a(Method::GET, "tasks", Value::Null).await;
    assert_eq!(all["totalSize"], 1, "they don't come back as new work");
}

#[tokio::test]
async fn a_muted_bot_hears_them_once_it_may_write_again() {
    let mut world = World::new().await;
    world.catch_up().await;
    let (id, turn) = world.working("Go").await;
    world.finish(turn, "Done.").await;
    world.catch_up().await;
    let (me, agent) = (world.me, world.agent_of(id).await);
    let total = async |world: &World| world.a2a(Method::GET, "tasks", Value::Null).await["totalSize"].clone();
    let new = NewMessage { text: "Hi".into(), tags: vec![Tag::Bot { bot: me }], ..NewMessage::default() };
    world
        .run(move |tx| {
            send_message(tx, User, agent, new)?;
            mute_connection(tx, User, me, None, true)
        })
        .await
        .unwrap();
    world.catch_up().await;
    assert_eq!(total(&world).await, 1);
    world.run(move |tx| mute_connection(tx, User, me, None, false)).await.unwrap();
    world.catch_up().await;
    assert_eq!(total(&world).await, 2);
    world.take_back().await;
    world.catch_up().await;
    let open = "SELECT count(*) FROM connections_requests WHERE state IN ('working', 'input_required')";
    let open: i64 =
        world.hub.read(move |connection| Ok(connection.query_row(open, [], |row| row.get(0))?)).await;
    assert_eq!(open, 0, "nothing waits for a bot without a key");
}

#[tokio::test]
async fn a_bot_over_mcp_answers_with_its_tools() {
    let mut world = World::new().await;
    world.allow(Rights { workers: 1, ..rights(world.machine) }).await;
    let id = world.ask(work("Go")).await.unwrap();
    world.prepare().await;
    world.started().await;
    let agent = world.agent_of(id).await;
    world.user_writes(agent, "Which color?").await;
    let question = world.load(id).await.questions[0].id;
    let me = world.me;
    let answer = json!({ "answer": "Blue" });
    world.run(move |tx| huxflux_connections::answer(tx, me, id, question, Some(&answer))).await.unwrap();
    assert_eq!(world.last_said(agent).await["text"], "Blue");
}

#[tokio::test]
async fn only_the_newest_open_request_of_that_chat_asks() {
    let mut world = World::new().await;
    world.catch_up().await;
    let (elsewhere, _) = world.working("Other work").await;
    let (first, _) = world.working("Go").await;
    let agent = world.agent_of(first).await;
    let more = NewRequest { kind: Kind::Message, to: Some(agent), title: None, ..work("And this") };
    let second = world.ask(more).await.unwrap();
    assert_eq!(world.agent_of(second).await, agent);
    world.user_writes(agent, "Which color?").await;
    assert_eq!(world.asked(second).await, ["The user writes to you: Which color?"]);
    assert_eq!(world.asked(first).await, [""; 0], "or it would be asked twice");
    assert_eq!(world.asked(elsewhere).await, [""; 0], "another chat");
}
