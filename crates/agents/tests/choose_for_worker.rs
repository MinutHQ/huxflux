use std::collections::BTreeMap;

use crate::support::{as_agent, create, end, hub, load, next_start, prepare, say};
use huxflux_agents::{
    Choice, NamedBy, Naming, Wanted, change_harness, check_planned, choice_for, choose_for_worker,
    set_naming, set_settings, settings,
};
use huxflux_kernel::{AgentId, ProjectId};
use huxflux_policy::{Caller, Subject};
use huxflux_protocol::{
    AGENT_SETTINGS, AgentSettings, HARNESSES, KnownHarness, KnownHarnesses, Outcome, TurnStarted,
};
use huxflux_testkit::{Hub, Runner};
use huxflux_tools::{Role, set_role};
use serde_json::{Value, json};

struct Pair {
    hub: Hub,
    runner: Runner,
    leader: AgentId,
    by_leader: Caller,
    worker: AgentId,
}

fn wanted(harness: Option<&str>, model: Option<&str>) -> Wanted {
    let own = |text: Option<&str>| text.map(ToOwned::to_owned);
    Wanted { account: None, harness: own(harness), model: own(model), effort: None }
}

/// A leader and its worker, on a machine that has two of three harnesses.
async fn pair() -> Pair {
    let hub = hub();
    // Its requests would come between.
    let off = Naming { by: NamedBy::Off, ..Naming::default() };
    hub.write(move |tx| set_naming(tx, Caller::User, off)).await.unwrap();
    let machine = hub.pair().await;
    let leader = create(&hub, Caller::User, machine).await;
    let project = Some(ProjectId::generate());
    hub.write(move |tx| set_role(tx, leader, Role::Leader, project)).await.unwrap();
    let by_leader = Caller::Agent(Subject { agent: leader, project });
    let worker = create(&hub, by_leader, machine).await;
    let mut runner = hub.connect(machine).await;
    prepare(&mut runner).await;
    prepare(&mut runner).await;
    let known = |name: &str, installed| KnownHarness {
        name: name.into(),
        title: name.into(),
        installed,
        install: None,
        sign_in: None,
        accounts: false,
    };
    let harnesses = vec![known("claude", true), known("codex", true), known("pi", false)];
    runner.say(HARNESSES, &KnownHarnesses { harnesses }).await;
    let options = json!([{ "value": "small" }, { "value": "large" }]);
    let offered = json!([
        { "id": "m", "category": "model", "currentValue": "small", "options": options },
        { "id": "how", "category": "mode", "currentValue": "ask", "options": [{ "value": "auto" }] },
    ]);
    let offered = AgentSettings { agent: leader, harness: "claude".into(), settings: offered };
    runner.say(AGENT_SETTINGS, &offered).await;
    Pair { hub, runner, leader, by_leader, worker }
}

impl Pair {
    async fn choose(&self, wanted: Wanted, reason: &'static str) -> Result<(), &'static str> {
        self.choose_as(self.by_leader, self.worker, wanted, reason).await
    }

    async fn choose_as(
        &self,
        caller: Caller,
        id: AgentId,
        wanted: Wanted,
        reason: &'static str,
    ) -> Result<(), &'static str> {
        let done = self.hub.write(move |tx| choose_for_worker(tx, caller, id, wanted, reason)).await;
        done.map_err(|error| error.code())
    }

    async fn set(&self, changes: Value) {
        let changes: BTreeMap<String, Option<Value>> = serde_json::from_value(changes).unwrap();
        let worker = self.worker;
        self.hub.write(move |tx| set_settings(tx, Caller::User, worker, changes)).await.unwrap();
    }

    async fn reason(&self) -> Option<String> {
        load(&self.hub, self.worker).await.chosen_because
    }
}

#[tokio::test]
async fn a_leader_changes_what_its_worker_runs_on_from_the_next_turn() {
    let mut pair = pair().await;
    assert_eq!(pair.choose(wanted(None, Some("large")), "Tests failed twice").await, Ok(()));
    assert_eq!(pair.reason().await.as_deref(), Some("Tests failed twice"));
    say(&pair.hub, pair.worker, "go").await;
    let (command, start) = next_start(&mut pair.runner).await;
    assert_eq!((start.harness.as_str(), json!(start.settings)), ("claude", json!({ "model": "large" })));
    pair.runner.done(command, &TurnStarted { session: None }).await;
    end(&mut pair.runner, start.turn, Outcome::Finished).await;

    assert_eq!(pair.choose(wanted(Some("codex"), None), "Knows this better").await, Ok(()));
    say(&pair.hub, pair.worker, "again").await;
    let (_, start) = next_start(&mut pair.runner).await;
    assert_eq!((start.harness.as_str(), json!(start.settings)), ("codex", json!({})));
}

#[tokio::test]
async fn the_reason_goes_when_the_user_chooses_something_else() {
    let pair = pair().await;
    pair.choose(wanted(None, Some("large")), "Hard").await.unwrap();
    pair.set(json!({ "fast": true })).await;
    assert_eq!(pair.reason().await.as_deref(), Some("Hard"), "that is about something else");
    pair.set(json!({ "model": "small" })).await;
    assert_eq!(pair.reason().await, None);
    pair.choose(wanted(None, Some("large")), "Hard").await.unwrap();
    let worker = pair.worker;
    let change = move |tx: &mut huxflux_store::Tx<'_>| {
        change_harness(tx, Caller::User, worker, ("codex", None), BTreeMap::new())
    };
    pair.hub.write(change).await.unwrap();
    assert_eq!(pair.reason().await, None);
}

#[tokio::test]
async fn a_leader_cannot_get_around_the_permission_mode() {
    let pair = pair().await;
    pair.set(json!({ "mode": "ask-always" })).await;
    let other = wanted(Some("codex"), None);
    assert_eq!(pair.choose(other, "x").await, Err("user_only"), "it would lose the mode");
    assert_eq!(pair.choose(wanted(None, Some("large")), "x").await, Ok(()));
    let worker = pair.worker;
    let chosen = pair.hub.read(move |connection| settings(connection, worker)).await.chosen;
    assert_eq!(json!(chosen), json!({ "mode": "ask-always", "model": "large" }));
}

#[tokio::test]
async fn only_its_leader_chooses_and_only_what_there_is() {
    let pair = pair().await;
    let (leader, worker) = (pair.by_leader, as_agent(pair.worker));
    let large = || wanted(None, Some("large"));
    assert_eq!(pair.choose_as(leader, pair.leader, large(), "x").await, Err("leaders_only"), "for itself");
    assert_eq!(pair.choose_as(worker, pair.worker, large(), "x").await, Err("leaders_only"));
    assert_eq!(pair.choose_as(Caller::User, pair.worker, large(), "x").await, Err("leaders_only"));
    assert_eq!(pair.choose(large(), " ").await, Err("reason_missing"));
    assert_eq!(pair.choose(wanted(Some("pi"), None), "x").await, Err("harness_missing"));
    assert_eq!(pair.choose(wanted(None, Some("huge")), "x").await, Err("no_such_model"));
    assert_eq!(pair.reason().await, None);
}

#[tokio::test]
async fn a_usage_limit_is_for_the_user_to_decide_about() {
    let mut pair = pair().await;
    say(&pair.hub, pair.worker, "go").await;
    let (command, start) = next_start(&mut pair.runner).await;
    pair.runner.done(command, &TurnStarted { session: None }).await;
    let used_up = Outcome::UsageLimit { message: "Used up".into(), resets_at_ms: None };
    end(&mut pair.runner, start.turn, used_up).await;
    assert_eq!(pair.choose(wanted(Some("codex"), None), "x").await, Err("usage_limit"));

    let leader = pair.leader;
    let choice = move |connection: &_| choice_for(connection, leader, Wanted::default());
    let choice = pair.hub.read(choice).await;
    assert_eq!(choice, Choice { account: None, harness: "claude".into(), model: None, effort: None });
    let planned = pair.hub.write(move |tx| check_planned(tx, leader, &choice)).await;
    assert!(planned.is_ok(), "a plan is for later");
}
