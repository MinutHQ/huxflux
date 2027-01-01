use std::collections::BTreeMap;

use crate::support::{
    a_bot, as_agent, bot_rights, end, hub, load, next_start, ready_agent, say, start, tell, working_agent,
};
use huxflux_agents::{SwitchCost, change_harness, machine_routes, set_settings, settings, switch_cost};
use huxflux_kernel::{AgentId, EntryId, TurnId};
use huxflux_policy::Caller;
use huxflux_protocol::{
    AGENT_SETTINGS, AgentSettings, Failure, HARNESSES, KnownHarness, KnownHarnesses, Outcome, StartTurn,
    TURN_CONTEXT, TURN_ENTRY, Tag, TurnContext, TurnEntry, TurnStarted,
};
use huxflux_testkit::{Hub, Runner};
use serde_json::{Value, json};

async fn change(
    hub: &Hub,
    caller: Caller,
    id: AgentId,
    harness: &'static str,
    model: Option<&str>,
) -> Result<(), &'static str> {
    let settings = model.map(|model| ("model".to_owned(), Some(json!(model)))).into_iter().collect();
    let changed = hub.write(move |tx| change_harness(tx, caller, id, (harness, None), settings)).await;
    changed.map_err(|error| error.code())
}

async fn switch(hub: &Hub, id: AgentId, harness: &'static str) {
    change(hub, Caller::User, id, harness, None).await.unwrap();
}

async fn reply(runner: &mut Runner, turn: TurnId, text: &str) {
    let content = json!({ "text": text });
    runner.say(TURN_ENTRY, &TurnEntry { turn, id: EntryId::generate(), kind: "text".into(), content }).await;
}

fn failed(code: &str) -> Outcome {
    Outcome::Failed(Failure { code: code.into(), message: String::new() })
}

/// Sends a message and confirms the turn. `session` is what the harness calls its conversation.
async fn turn(hub: &Hub, runner: &mut Runner, agent: AgentId, text: &str, session: &str) -> StartTurn {
    say(hub, agent, text).await;
    let (command, start) = next_start(runner).await;
    runner.done(command, &TurnStarted { session: Some(session.into()) }).await;
    start
}

async fn cost(hub: &Hub, id: AgentId, harness: Option<&'static str>) -> SwitchCost {
    hub.read(move |connection| {
        switch_cost(connection, id, harness.map(|harness| harness.parse().unwrap()).as_ref())
    })
    .await
}

/// How a turn starts: the harness, its session, and whether it gets a handover.
fn shape(start: &StartTurn) -> (&str, Option<&str>, bool) {
    (&start.harness, start.session.as_deref(), start.handover)
}

#[tokio::test]
async fn a_harness_continues_its_own_session_and_gets_what_it_missed() {
    let hub = hub();
    let (agent, mut runner, first) = working_agent(&hub).await;
    switch(&hub, agent, "codex").await;
    reply(&mut runner, first, "Done.").await;
    end(&mut runner, first, Outcome::Finished).await;
    assert_eq!(load(&hub, agent).await.harness, "codex");

    let second = turn(&hub, &mut runner, agent, "second", "codex-1").await;
    assert_eq!(shape(&second), ("codex", None, true));
    assert_eq!(second.message.text, "second", "exactly as it was written");
    reply(&mut runner, second.turn, "Done too.").await;
    end(&mut runner, second.turn, Outcome::Finished).await;
    let third = turn(&hub, &mut runner, agent, "third", "codex-1").await;
    assert_eq!(shape(&third), ("codex", Some("codex-1"), false));
    end(&mut runner, third.turn, Outcome::Finished).await;

    switch(&hub, agent, "claude").await;
    let fourth = turn(&hub, &mut runner, agent, "fourth", "session-1").await;
    assert_eq!(shape(&fourth), ("claude", Some("session-1"), true));
    end(&mut runner, fourth.turn, Outcome::Finished).await;
    let fifth = turn(&hub, &mut runner, agent, "fifth", "session-1").await;
    assert_eq!(shape(&fifth), ("claude", Some("session-1"), false));
}

#[tokio::test]
async fn a_handover_that_may_have_been_lost_is_sent_again() {
    let hub = hub();
    let (agent, mut runner, first) = working_agent(&hub).await;
    end(&mut runner, first, Outcome::Finished).await;
    switch(&hub, agent, "codex").await;
    let start = turn(&hub, &mut runner, agent, "second", "codex-1").await;
    end(&mut runner, start.turn, failed("harness_failed")).await;
    let start = turn(&hub, &mut runner, agent, "third", "codex-2").await;
    assert_eq!(shape(&start), ("codex", None, true), "from the start, so that nothing is in there twice");
    reply(&mut runner, start.turn, "I see.").await;
    end(&mut runner, start.turn, failed("harness_failed")).await;
    let start = turn(&hub, &mut runner, agent, "fourth", "codex-2").await;
    assert_eq!(shape(&start), ("codex", Some("codex-2"), false));
}

#[tokio::test]
async fn a_failed_start_changes_nothing() {
    let hub = hub();
    let (agent, mut runner, first) = working_agent(&hub).await;
    end(&mut runner, first, Outcome::Finished).await;
    switch(&hub, agent, "codex").await;
    say(&hub, agent, "second").await;
    let (command, _) = next_start(&mut runner).await;
    runner.fail(command, "sign_in_required").await;
    let start = turn(&hub, &mut runner, agent, "third", "codex-1").await;
    assert_eq!(shape(&start), ("codex", None, true));
}

#[tokio::test]
async fn each_harness_keeps_its_own_settings() {
    let hub = hub();
    let (agent, mut runner, first) = working_agent(&hub).await;
    let chosen = async || json!(hub.read(move |connection| settings(connection, agent)).await.chosen);
    let model = |value: &str| BTreeMap::from([("model".to_owned(), Some(json!(value)))]);
    let opus = model("opus");
    hub.write(move |tx| set_settings(tx, Caller::User, agent, opus)).await.unwrap();
    change(&hub, Caller::User, agent, "codex", Some("gpt")).await.unwrap();
    assert_eq!(chosen().await, json!({ "model": "gpt" }));

    // The turn that runs is still with the other one.
    let offered =
        |harness: &str| AgentSettings { agent, harness: harness.into(), settings: json!([harness]) };
    runner.say(AGENT_SETTINGS, &offered("claude")).await;
    let now = async || hub.read(move |connection| settings(connection, agent)).await.offered;
    assert_eq!(now().await, None);
    end(&mut runner, first, Outcome::Finished).await;
    let second = turn(&hub, &mut runner, agent, "second", "codex-1").await;
    assert_eq!(json!(second.settings), json!({ "model": "gpt" }));
    runner.say(AGENT_SETTINGS, &offered("codex")).await;
    assert_eq!(now().await, Some(json!(["codex"])));
    switch(&hub, agent, "claude").await;
    assert_eq!((chosen().await, now().await), (json!({ "model": "opus" }), Some(json!(["claude"]))));
}

#[tokio::test]
async fn the_cost_is_known_before_the_change() {
    let hub = hub();
    let (agent, mut runner, first) = working_agent(&hub).await;
    reply(&mut runner, first, &"x".repeat(4000)).await;
    runner.say(TURN_CONTEXT, &TurnContext { turn: first, tokens: 30_000, size: None }).await;
    end(&mut runner, first, Outcome::Finished).await;
    let known = SwitchCost { tokens: Some(30_000), handover_tokens: 0 };
    assert_eq!(cost(&hub, agent, None).await, known, "after a change of model");
    let new = cost(&hub, agent, Some("codex")).await;
    assert!((1000..1020).contains(&new.handover_tokens), "{new:?}");
    assert_eq!(new.tokens, Some(new.handover_tokens));

    switch(&hub, agent, "codex").await;
    let second = turn(&hub, &mut runner, agent, "second", "codex-1").await;
    end(&mut runner, second.turn, Outcome::Finished).await;
    assert_eq!(cost(&hub, agent, None).await.tokens, None, "it didn't say");
    let back = cost(&hub, agent, Some("claude")).await;
    assert_eq!(back.tokens, Some(30_000 + back.handover_tokens));
    assert!((1..10).contains(&back.handover_tokens), "{back:?}");
}

#[tokio::test]
async fn only_the_user_changes_it_and_only_to_what_is_installed() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    assert_eq!(change(&hub, as_agent(agent), agent, "codex", None).await, Err("user_only"));
    let harness = |name: &str, installed| KnownHarness {
        name: name.into(),
        title: name.into(),
        installed,
        install: None,
        sign_in: None,
        accounts: false,
    };
    let harnesses = vec![harness("claude", true), harness("codex", true), harness("pi", false)];
    runner.say(HARNESSES, &KnownHarnesses { harnesses }).await;
    for harness in ["pi", "unknown"] {
        assert_eq!(change(&hub, Caller::User, agent, harness, None).await, Err("harness_missing"));
    }
    switch(&hub, agent, "claude").await;
    switch(&hub, agent, "codex").await;
    let events = hub.events_about(&format!("agent:{agent}")).await;
    assert_eq!(events.iter().filter(|kind| *kind == "agent.harness_changed").count(), 1);
    say(&hub, agent, "first").await;
    assert_eq!(shape(&next_start(&mut runner).await.1), ("codex", None, false), "nothing was said yet");
}

#[tokio::test]
async fn only_the_machine_of_a_turn_gets_its_handover() {
    let hub = hub();
    let (machine, token) = hub.pair_with_token().await;
    let (_, other) = hub.pair_with_token().await;
    let bot = a_bot(&hub, "Helper", bot_rights(machine)).await;
    let agent = crate::support::create(&hub, Caller::Outside(bot), machine).await;
    let mut runner = hub.connect(machine).await;
    crate::support::prepare(&mut runner).await;
    say(&hub, agent, "one").await;
    let first = start(&mut runner, "one").await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let app = machine_routes().with_state(huxflux_web::Web::new(hub.store.clone()));
    tokio::spawn(async move { axum::serve(listener, app).await });
    let get = async |token: &str, turn: TurnId| {
        let client = huxflux_testkit::Client::new(&url, Some(token.into()));
        let path = format!("/v1/turns/{turn}/handover");
        client.send(reqwest::Method::GET, &path, &Value::Null).await
    };
    assert_eq!(get(&token, first).await.0, 404, "it has seen everything");
    end(&mut runner, first, Outcome::Finished).await;
    tell(&hub, Caller::User, agent, "only for the bot", vec![Tag::Bot { bot }]).await.unwrap();
    switch(&hub, agent, "codex").await;
    say(&hub, agent, "two").await;
    let (command, second) = next_start(&mut runner).await;
    assert_eq!(get(&other, second.turn).await.0, 404);
    assert_eq!(get("wrong", second.turn).await.0, 401);
    let (status, handover) = get(&token, second.turn).await;
    assert_eq!(
        (status.as_u16(), handover["text"].as_str()),
        (200, Some("User:\none")),
        "without its own message"
    );
    runner.done(command, &TurnStarted { session: None }).await;
    assert_eq!(get(&token, second.turn).await.1["text"], "User:\none", "also when it asks again");
    end(&mut runner, second.turn, Outcome::Finished).await;
    assert_eq!(get(&token, second.turn).await.0, 404);
}
