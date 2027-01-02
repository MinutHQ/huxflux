use std::time::Duration;

use crate::files::with_files_and;
use crate::support::Machine;
use huxflux_agents::{
    Activity, Delivery, answer_question, open_questions, set_settings, settings, stop_agent,
};
use huxflux_kernel::AgentId;
use huxflux_policy::Caller;
use serde_json::{Value, json};

fn ended(state: &str, reason: Option<&str>) -> (String, Option<String>) {
    (state.into(), reason.map(Into::into))
}

async fn stop(machine: &Machine, agent: AgentId) {
    machine.hub.write(move |tx| stop_agent(tx, Caller::User, agent)).await.unwrap();
}

#[tokio::test]
async fn a_message_becomes_a_turn_and_its_text_is_complete() {
    let machine = Machine::start("", |_| {}).await;
    let agent = machine.agent().await;
    machine.say(agent, "flood 500\nsay !").await;
    assert_eq!(machine.outcome(agent).await, ended("finished", None));
    let expected = "x".repeat(500) + "!";
    assert_eq!(machine.texts(agent).await, ["flood 500\nsay !", &expected]);
}

#[tokio::test]
async fn an_updated_tool_call_stays_one_entry() {
    let machine = Machine::start("", |_| {}).await;
    let agent = machine.agent().await;
    let call = r#"update {"sessionUpdate":"tool_call","toolCallId":"1","title":"Read","status":"pending"}"#;
    let done = r#"update {"sessionUpdate":"tool_call_update","toolCallId":"1","status":"completed"}"#;
    machine.say(agent, &format!("{call}\n{done}")).await;
    assert_eq!(machine.outcome(agent).await, ended("finished", None));
    let entries = machine.transcript(agent).await;
    assert_eq!(entries.len(), 2);
    assert_eq!(
        (&entries[1].content["title"], &entries[1].content["status"]),
        (&json!("Read"), &json!("completed"))
    );
}

#[tokio::test]
async fn agents_continue_while_the_hub_is_away() {
    let mut machine = Machine::start("", |_| {}).await;
    let agent = machine.agent().await;
    // The second wait keeps the turn running until the test has seen it.
    let task = "say before\nwait\nflood 300\nwait";
    machine.say(agent, task).await;
    machine.until_texts(agent, &[task, "before"]).await;
    machine.cut().await;
    machine.until_activity(agent, Activity::Unreachable).await;
    // It waits in the hub, and reaches the running turn after reconnecting.
    machine.send(agent, "go", Delivery::ThisTurn).await;
    machine.reconnect();
    machine.until_activity(agent, Activity::Working).await;
    machine.cut().await;
    machine.reconnect();
    let after = "heard go".to_owned() + &"x".repeat(300);
    machine.until_texts(agent, &[task, "before", "go", &after]).await;
    machine.send(agent, "end", Delivery::ThisTurn).await;
    assert_eq!(machine.outcome(agent).await, ended("finished", None));
    assert_eq!(machine.texts(agent).await[1..], ["before", "go", &after, "end", "heard end"]);
}

#[tokio::test]
async fn what_the_agent_says_after_a_message_comes_after_it() {
    let machine = Machine::start("", |_| {}).await;
    let agent = machine.agent().await;
    let task = "say before\nwait\nflood 2000\nwait\nsay end";
    machine.say(agent, task).await;
    machine.until_texts(agent, &[task, "before"]).await;
    let mut expected = vec![task.to_owned(), "before".to_owned()];
    for (message, answer) in [("one", "x".repeat(2000)), ("two", "end".to_owned())] {
        machine.send(agent, message, Delivery::ThisTurn).await;
        expected.extend([message.to_owned(), format!("heard {message}{answer}")]);
        let expected: Vec<_> = expected.iter().map(String::as_str).collect();
        machine.until_texts(agent, &expected).await;
    }
    assert_eq!(machine.outcome(agent).await, ended("finished", None));
}

#[tokio::test]
async fn a_turn_that_dies_with_the_runner_is_reported_and_the_queue_continues() {
    let mut machine = Machine::start("", |_| {}).await;
    let agent = machine.agent().await;
    machine.say(agent, "say one\nwait").await;
    machine.until_texts(agent, &["say one\nwait", "one"]).await;
    machine.say(agent, "say two").await;
    machine.restart().await;
    machine.until_texts(agent, &["say one\nwait", "one", "say two", "two"]).await;
    assert_eq!(machine.outcome(agent).await, ended("finished", None));
}

#[tokio::test]
async fn a_turn_stops_when_asked() {
    let machine = Machine::start("", |_| {}).await;
    let agent = machine.agent().await;
    machine.say(agent, "wait").await;
    machine.until_activity(agent, Activity::Working).await;
    stop(&machine, agent).await;
    assert_eq!(machine.outcome(agent).await, ended("stopped", None));
}

#[tokio::test]
async fn an_agent_that_ignores_stop_is_ended() {
    let machine = Machine::start("", |_| {}).await;
    let agent = machine.agent().await;
    machine.say(agent, "say busy\nhang").await;
    machine.until_texts(agent, &["say busy\nhang", "busy"]).await;
    stop(&machine, agent).await;
    assert_eq!(machine.outcome(agent).await, ended("stopped", None));
    machine.say(agent, "say again").await;
    assert_eq!(machine.outcome(agent).await, ended("finished", None));
}

#[tokio::test]
async fn an_agent_can_be_stopped_while_it_starts() {
    let machine = Machine::start("slow-start", |_| {}).await;
    let agent = machine.agent().await;
    machine.say(agent, "say never").await;
    machine.until_activity(agent, Activity::Starting).await;
    stop(&machine, agent).await;
    assert_eq!(machine.outcome(agent).await, ended("stopped", None));
}

#[tokio::test]
async fn a_program_is_used_again_until_it_was_idle_for_long() {
    // This agent can't continue a conversation after its program has ended.
    let machine = Machine::start("no-resume", |_| {}).await;
    let agent = machine.agent().await;
    for _ in 0..2 {
        machine.say(agent, "say hi").await;
        assert_eq!(machine.outcome(agent).await, ended("finished", None));
    }

    let (machine, _) = with_files_and("no-resume", 0, |setup| setup.idle = Duration::ZERO).await;
    let agent = machine.agent().await;
    machine.say(agent, "say hi").await;
    assert_eq!(machine.outcome(agent).await, ended("finished", None));
    machine.say(agent, "before").await;
    assert_eq!(machine.outcome(agent).await, ended("finished", None));
    let heard = machine.texts(agent).await.pop().unwrap();
    assert!(heard.contains("User:\nsay hi"), "a new session gets everything: {heard}");
}

#[tokio::test]
async fn a_conversation_continues_after_its_program_was_ended() {
    let machine = Machine::start("", |setup| setup.idle = Duration::ZERO).await;
    let agent = machine.agent().await;
    for _ in 0..3 {
        machine.say(agent, "say hi").await;
        assert_eq!(machine.outcome(agent).await, ended("finished", None));
    }
}

#[tokio::test]
async fn questions_reach_the_user_and_answers_the_agent() {
    let machine = Machine::start("", |_| {}).await;
    let agent = machine.agent().await;
    machine.say(agent, "ask Delete it?").await;
    machine.until_activity(agent, Activity::WaitingForUser).await;
    let question = machine.hub.read(move |connection| open_questions(connection, agent)).await.remove(0);
    assert_eq!(question.content["tool_call"]["title"], "Delete it?");
    let answer = json!({ "choice": "yes" });
    machine.hub.write(move |tx| answer_question(tx, Caller::User, question.id, answer)).await.unwrap();
    assert_eq!(machine.outcome(agent).await, ended("finished", None));
    assert!(machine.texts(agent).await[1].contains("\"optionId\":\"yes\""));
}

#[tokio::test]
async fn a_withdrawn_question_no_longer_waits_for_the_user() {
    let machine = Machine::start("", |_| {}).await;
    let agent = machine.agent().await;
    machine.say(agent, "withdraw Delete it?\nsay never mind\nwait").await;
    machine.until_texts(agent, &["withdraw Delete it?\nsay never mind\nwait", "never mind"]).await;
    assert_eq!(machine.activity(agent).await, Activity::Working);
}

#[tokio::test]
async fn failures_say_what_to_do() {
    let machine = Machine::start("signed-out", |_| {}).await;
    let agent = machine.agent().await;
    machine.say(agent, "say hi").await;
    assert_eq!(machine.outcome(agent).await, ended("failed", Some("sign_in_required")));
    for (harness, reason) in [("missing", "harness_missing"), ("nobody", "unknown_harness")] {
        let agent = machine
            .try_create(huxflux_agents::NewAgent { harness: harness.into(), ..machine.new_agent() })
            .await;
        machine.say(agent, "say hi").await;
        assert_eq!(machine.outcome(agent).await, ended("failed", Some(reason)));
    }
}

#[tokio::test]
async fn a_crash_ends_only_that_agents_turn() {
    let machine = Machine::start("", |_| {}).await;
    let (one, other) = (machine.agent().await, machine.agent().await);
    machine.say(other, "wait").await;
    machine.until_activity(other, Activity::Working).await;
    machine.say(one, "crash out of memory").await;
    assert_eq!(machine.outcome(one).await, ended("failed", Some("harness_ended")));
    assert_eq!(machine.activity(other).await, Activity::Working);
    machine.say(one, "say back").await;
    assert_eq!(machine.outcome(one).await, ended("finished", None));
}

#[tokio::test]
async fn a_full_buffer_pauses_agents_and_loses_nothing() {
    let mut machine = Machine::start("", |setup| setup.max_buffer = 2000).await;
    let agent = machine.agent().await;
    machine.say(agent, "say a\nwait\nflood 20000").await;
    machine.until_texts(agent, &["say a\nwait\nflood 20000", "a"]).await;
    machine.send(agent, "go", Delivery::ThisTurn).await;
    machine.cut().await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    machine.reconnect();
    assert_eq!(machine.outcome(agent).await, ended("finished", None));
    let text = machine.texts(agent).await.concat();
    assert_eq!(text.chars().filter(|letter| *letter == 'x').count(), 20_000);
}

#[tokio::test]
async fn many_agents_work_at_once() {
    let machine = Machine::start("", |_| {}).await;
    let mut agents = Vec::new();
    for _ in 0..12 {
        let agent = machine.agent().await;
        machine.say(agent, "flood 200\nsay done").await;
        agents.push(agent);
    }
    for agent in agents {
        assert_eq!(machine.outcome(agent).await, ended("finished", None));
        assert!(machine.texts(agent).await[1].ends_with("xdone"));
    }
}

async fn set(machine: &Machine, agent: AgentId, changes: Value) {
    let changes = serde_json::from_value(changes).unwrap();
    machine.hub.write(move |tx| set_settings(tx, Caller::User, agent, changes)).await.unwrap();
}

/// What applies now, as the hub knows it.
async fn mode(machine: &Machine, agent: AgentId) -> Value {
    let known = machine.hub.read(move |connection| settings(connection, agent)).await;
    known.offered.unwrap()[0]["currentValue"].take()
}

#[tokio::test]
async fn chosen_settings_apply_at_the_start_between_turns_and_after_a_restart() {
    let mut machine = Machine::start("", |_| {}).await;
    let agent = machine.agent().await;
    set(&machine, agent, json!({ "mode": "edit" })).await;
    machine.say(agent, "mode").await;
    machine.until_texts(agent, &["mode", "edit"]).await;
    assert_eq!(mode(&machine, agent).await, "edit");

    set(&machine, agent, json!({ "mode": "auto", "model": "large" })).await;
    machine.say(agent, "mode").await;
    machine.until_texts(agent, &["mode", "edit", "mode", "auto"]).await;
    assert_eq!(machine.outcome(agent).await, ended("finished", None));

    machine.restart().await;
    // What the agent itself changes lasts until the turn is over.
    machine.say(agent, "mode\nchange-mode ask\nmode").await;
    machine.say(agent, "mode").await;
    let after = ["mode\nchange-mode ask\nmode", "autoask", "mode", "auto"];
    machine.until_texts(agent, &[&["mode", "edit", "mode", "auto"], &after[..]].concat()).await;
    machine.outcome(agent).await;
    assert_eq!(mode(&machine, agent).await, "auto");

    set(&machine, agent, json!({ "mode": null, "model": null })).await;
    machine.say(agent, "mode").await;
    assert_eq!(machine.outcome(agent).await, ended("finished", None));
    assert_eq!(machine.texts(agent).await.last().unwrap(), "ask", "the harness chooses again");
}

#[tokio::test]
async fn a_change_that_the_agent_makes_is_told_at_once() {
    let machine = Machine::start("", |_| {}).await;
    let agent = machine.agent().await;
    machine.say(agent, "change-mode edit\nsay changed\nwait").await;
    machine.until_texts(agent, &["change-mode edit\nsay changed\nwait", "changed"]).await;
    assert_eq!(mode(&machine, agent).await, "edit");
}

#[tokio::test]
async fn a_turn_fails_if_a_choice_cannot_apply() {
    for (quirks, changes, code) in [
        ("", json!({ "mode": "wild" }), "invalid_setting"),
        ("no-settings", json!({ "mode": "ask" }), "unknown_setting"),
        ("stubborn", json!({ "mode": "edit" }), "settings_conflict"),
    ] {
        let machine = Machine::start(quirks, |_| {}).await;
        let agent = machine.agent().await;
        set(&machine, agent, changes).await;
        machine.say(agent, "say something").await;
        assert_eq!(machine.outcome(agent).await, ended("failed", Some(code)));
        assert_eq!(machine.texts(agent).await, [""; 0], "the agent never got the message");
        let known = machine.hub.read(move |connection| settings(connection, agent)).await;
        assert!(known.offered.is_some(), "the user sees what there is to choose");
    }
}
