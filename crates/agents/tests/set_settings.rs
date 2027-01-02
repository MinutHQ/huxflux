use std::collections::BTreeMap;

use crate::support::{
    as_agent, create, end, hub, lead, new_agent, next_start, ready_agent, say, working_agent,
};
use huxflux_agents::{
    KnownSettings, NewAgent, OfferedFrom, Settings, create_agent, harness_settings, set_settings, settings,
};
use huxflux_kernel::{AgentId, MachineId};
use huxflux_policy::Caller;
use huxflux_protocol::{AGENT_SETTINGS, AgentSettings, Outcome, TurnStarted};
use huxflux_testkit::Hub;
use serde_json::{Value, json};

fn offer(model: &str, mode: &str) -> Value {
    let options =
        |values: &[&str]| -> Value { values.iter().map(|value| json!({ "value": value })).collect() };
    let ways = if model == "large" { options(&["ask", "auto"]) } else { options(&["ask", "edit"]) };
    json!([
        { "id": "m", "category": "model", "currentValue": model, "options": options(&["small", "large"]) },
        { "id": "how", "category": "mode", "currentValue": mode, "options": ways },
    ])
}

async fn set(hub: &Hub, caller: Caller, id: AgentId, changes: Value) -> Result<(), &'static str> {
    let changes: BTreeMap<String, Option<Value>> = serde_json::from_value(changes).unwrap();
    hub.write(move |tx| set_settings(tx, caller, id, changes)).await.map_err(|error| error.code())
}

async fn load(hub: &Hub, id: AgentId) -> Settings {
    hub.read(move |connection| settings(connection, id)).await
}

async fn chosen(hub: &Hub, id: AgentId) -> Value {
    json!(load(hub, id).await.chosen)
}

#[tokio::test]
async fn every_turn_starts_with_what_the_user_chose() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    assert_eq!(set(&hub, Caller::User, agent, json!({ "mode": "plan" })).await, Ok(()));
    assert_eq!(runner.pending().await, [], "a running turn keeps what it started with");
    end(&mut runner, turn, Outcome::Finished).await;
    for text in ["second", "third"] {
        say(&hub, agent, text).await;
        let (command, start) = next_start(&mut runner).await;
        assert_eq!(json!(start.settings), json!({ "mode": "plan" }));
        runner.done(command, &TurnStarted { session: None }).await;
        end(&mut runner, start.turn, Outcome::Finished).await;
    }
    assert_eq!(set(&hub, Caller::User, agent, json!({ "mode": null })).await, Ok(()));
    say(&hub, agent, "fourth").await;
    assert_eq!(json!(next_start(&mut runner).await.1.settings), json!({}));
}

#[tokio::test]
async fn an_agent_never_chooses_settings() {
    let hub = hub();
    let machine = hub.pair().await;
    let agent = create(&hub, Caller::User, machine).await;
    assert_eq!(set(&hub, as_agent(agent), agent, json!({ "mode": "auto" })).await, Err("user_only"));
    let start = |caller| {
        let settings = BTreeMap::from([("mode".to_owned(), json!("auto"))]);
        let new = NewAgent { settings, ..new_agent(machine, "x") };
        hub.write(move |tx| create_agent(tx, caller, new))
    };
    assert_eq!(start(lead(&hub, agent).await).await.unwrap_err().code(), "user_only");
    assert!(start(Caller::User).await.is_ok());
    assert_eq!(chosen(&hub, agent).await, json!({}));
}

#[tokio::test]
async fn a_choice_is_checked_against_what_the_harness_offers() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let set = async |changes| set(&hub, Caller::User, agent, changes).await;
    runner
        .say(
            AGENT_SETTINGS,
            &AgentSettings { agent, harness: "claude".into(), settings: offer("small", "ask") },
        )
        .await;
    assert_eq!(set(json!({ "mode": "wild" })).await, Err("invalid_setting"));
    assert_eq!(set(json!({ "mood": "good" })).await, Err("unknown_setting"));
    assert_eq!(set(json!({ "how": "edit", "mode": "wild", "model": "small" })).await, Err("invalid_setting"));
    assert_eq!(chosen(&hub, agent).await, json!({}), "all or nothing");

    assert_eq!(set(json!({ "mode": "edit" })).await, Ok(()));
    assert_eq!(chosen(&hub, agent).await, json!({ "how": "edit" }));
    assert_eq!(set(json!({ "mode": "ask" })).await, Ok(()));
    assert_eq!(chosen(&hub, agent).await, json!({ "how": "ask" }), "one setting has one value");
    assert_eq!(set(json!({ "mode": "auto" })).await, Err("invalid_setting"));
    assert_eq!(set(json!({ "mode": "auto", "model": "large" })).await, Ok(()), "large may offer it");
    assert_eq!(set(json!({ "mode": null, "m": null })).await, Ok(()));
    assert_eq!(chosen(&hub, agent).await, json!({}));

    runner.say(AGENT_SETTINGS, &AgentSettings { agent, harness: "claude".into(), settings: json!([]) }).await;
    assert_eq!(set(json!({ "mode": "ask" })).await, Err("unknown_setting"), "this harness has none");
}

#[tokio::test]
async fn a_name_chosen_before_the_list_was_known_is_replaced() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    set(&hub, Caller::User, agent, json!({ "mode": "ask" })).await.unwrap();
    runner
        .say(
            AGENT_SETTINGS,
            &AgentSettings { agent, harness: "claude".into(), settings: offer("small", "ask") },
        )
        .await;
    set(&hub, Caller::User, agent, json!({ "how": "edit" })).await.unwrap();
    assert_eq!(chosen(&hub, agent).await, json!({ "how": "edit" }));
}

#[tokio::test]
async fn what_there_is_to_choose_is_shown_before_the_first_turn() {
    let hub = hub();
    let (first, mut runner) = ready_agent(&hub).await;
    assert_eq!(load(&hub, first).await.offered, None);
    runner
        .say(
            AGENT_SETTINGS,
            &AgentSettings { agent: first, harness: "claude".into(), settings: offer("small", "ask") },
        )
        .await;
    runner
        .say(
            AGENT_SETTINGS,
            &AgentSettings { agent: first, harness: "claude".into(), settings: offer("small", "ask") },
        )
        .await;
    let known = load(&hub, first).await;
    assert_eq!((known.offered, known.offered_to_another), (Some(offer("small", "ask")), false));
    let model = async || crate::support::load(&hub, first).await.model.map(|model| model.value);
    assert_eq!(model().await.as_deref(), Some("small"), "what the harness has by itself");
    set(&hub, Caller::User, first, json!({ "model": "large" })).await.unwrap();
    assert_eq!(model().await.as_deref(), Some("large"));
    set(&hub, Caller::User, first, json!({ "model": null })).await.unwrap();
    let changed = hub.events_about(&format!("agent:{first}")).await;
    assert_eq!(changed.iter().filter(|kind| *kind == "agent.settings_changed").count(), 3);

    let machine = crate::support::load(&hub, first).await.machine;
    let second = create(&hub, Caller::User, machine).await;
    let borrowed = load(&hub, second).await;
    assert_eq!((borrowed.offered, borrowed.offered_to_another), (Some(offer("small", "ask")), true));
    let choice = json!({ "mode": "only-here" });
    assert_eq!(set(&hub, Caller::User, second, choice).await, Ok(()), "it may differ, so the machine checks");
    let elsewhere = hub.pair().await;
    let third = create(&hub, Caller::User, elsewhere).await;
    assert_eq!(load(&hub, third).await.offered, None);
}

#[tokio::test]
async fn a_page_for_a_new_agent_knows_what_others_were_offered() {
    let hub = hub();
    let of = async |machine: MachineId, harness: &'static str| {
        hub.read(move |connection| harness_settings(connection, machine, harness)).await
    };
    let (agent, mut runner) = ready_agent(&hub).await;
    let machine = crate::support::load(&hub, agent).await.machine;
    let nothing = of(machine, "claude").await;
    assert_eq!((nothing.offered, nothing.from, nothing.known), (None, None, KnownSettings::default()));

    let mut settings = offer("small", "ask");
    settings[1]["options"] = json!([{ "value": "ask" }, { "value": "plan" }]);
    let said = AgentSettings { agent, harness: "claude".into(), settings: settings.clone() };
    runner.say(AGENT_SETTINGS, &said).await;
    let here = of(machine, "claude").await;
    assert_eq!((here.offered.as_ref(), here.from), (Some(&settings), Some(OfferedFrom::Machine)));
    assert_eq!(here.known.plan.as_ref().map(|plan| plan.setting.as_str()), Some("how"));
    assert_eq!(load(&hub, agent).await.known, here.known);
    assert_eq!(of(machine, "codex").await.offered, None);

    let elsewhere = of(hub.pair().await, "claude").await;
    assert_eq!((elsewhere.offered, elsewhere.from), (Some(settings), Some(OfferedFrom::AnotherMachine)));
}

#[tokio::test]
async fn a_machine_can_only_report_about_its_own_agents() {
    let hub = hub();
    let (agent, _runner) = ready_agent(&hub).await;
    let other = hub.pair().await;
    let mut other = hub.connect(other).await;
    other
        .say(
            AGENT_SETTINGS,
            &AgentSettings { agent, harness: "claude".into(), settings: offer("small", "ask") },
        )
        .await;
    assert_eq!(load(&hub, agent).await.offered, None);
}

#[tokio::test]
async fn a_change_shows_at_once_and_what_was_taken_back_is_unknown() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let told = AgentSettings { agent, harness: "claude".into(), settings: offer("small", "ask") };
    runner.say(AGENT_SETTINGS, &told).await;
    let now = async || {
        let all = load(&hub, agent).await;
        assert_eq!(all.harness, "claude");
        let offered = all.offered.unwrap();
        [offered[0]["currentValue"].clone(), offered[1]["currentValue"].clone()]
    };
    let changes = json!({ "model": "large", "mode": "auto" });
    assert_eq!(set(&hub, Caller::User, agent, changes).await, Ok(()));
    assert_eq!(now().await, ["large", "auto"]);
    assert_eq!(set(&hub, Caller::User, agent, json!({ "mode": null })).await, Ok(()));
    assert_eq!(now().await, [json!("large"), Value::Null]);

    runner.say(AGENT_SETTINGS, &told).await;
    assert_eq!(now().await, ["small", "ask"], "the harness knows better, also if it says the same as before");
}

#[tokio::test]
async fn only_other_choices_are_news_for_new_chats() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let mut settings = offer("small", "ask");
    let mut news = Vec::new();
    for change in ["first", "only the mode", "another model"] {
        match change {
            "only the mode" => settings[1]["currentValue"] = json!("edit"),
            "another model" => settings[0]["options"][0]["value"] = json!("tiny"),
            _ => {}
        }
        let told = AgentSettings { agent, harness: "claude".into(), settings: settings.clone() };
        runner.say(AGENT_SETTINGS, &told).await;
        news.push(hub.events_about("harness_settings").await.len());
    }
    assert_eq!(news, [1, 1, 2]);
}
