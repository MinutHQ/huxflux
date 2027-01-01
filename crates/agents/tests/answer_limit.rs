use std::{collections::BTreeMap, path::PathBuf, time::Duration};

use crate::support::{
    as_agent, end, hub_at, load, migrations, next_start, ready_agent, say, send, start, working_agent,
};
use huxflux_agents::{
    Activity, Delivery, LimitChoice, UsageService, answer_limit, change_harness, is_active, set_limits,
    stop_agent, transcript,
};
use huxflux_kernel::{AgentId, EntryId, ProjectId, Supervisor, TurnId};
use huxflux_policy::Caller;
use huxflux_protocol::{Outcome, StartTurn, TURN_ENTRY, TurnEntry, TurnStarted};
use huxflux_store::{Clock, Store};
use huxflux_testkit::{Hub, Runner};
use huxflux_tools::{Role, set_role};
use jiff::Timestamp;
use serde_json::json;

const HOUR: Duration = Duration::from_hours(1);
const HOUR_MS: i64 = 3_600_000;

struct Limited {
    hub: Hub,
    clock: Clock,
    agent: AgentId,
    runner: Runner,
    turn: TurnId,
}

fn limit(resets_at_ms: Option<i64>) -> Outcome {
    Outcome::UsageLimit { message: "Used up".into(), resets_at_ms }
}

async fn reply(runner: &mut Runner, turn: TurnId) {
    let content = json!({ "text": "Half done" });
    runner.say(TURN_ENTRY, &TurnEntry { turn, id: EntryId::generate(), kind: "text".into(), content }).await;
}

/// An agent whose first turn reached a limit that resets after an hour.
async fn limited(replied: bool) -> Limited {
    let clock = Clock::stopped_at(Timestamp::UNIX_EPOCH);
    let hub = hub_at(clock.clone());
    let (agent, mut runner, turn) = working_agent(&hub).await;
    if replied {
        reply(&mut runner, turn).await;
    }
    end(&mut runner, turn, limit(Some(HOUR_MS))).await;
    Limited { hub, clock, agent, runner, turn }
}

impl Limited {
    async fn choose(&self, choice: LimitChoice) -> Result<(), &'static str> {
        self.choose_as(Caller::User, choice).await
    }

    async fn choose_as(&self, caller: Caller, choice: LimitChoice) -> Result<(), &'static str> {
        let agent = self.agent;
        let chosen = self.hub.write(move |tx| answer_limit(tx, caller, agent, choice)).await;
        chosen.map_err(|error| error.code())
    }

    async fn step(&self) -> Option<i64> {
        UsageService { store: self.hub.store.clone() }.step().await.unwrap()
    }

    async fn activity(&self) -> Activity {
        load(&self.hub, self.agent).await.activity
    }

    async fn switch(&self, harness: &'static str) {
        let agent = self.agent;
        let change = move |tx: &mut huxflux_store::Tx<'_>| {
            change_harness(tx, Caller::User, agent, (harness, None), BTreeMap::new())
        };
        self.hub.write(change).await.unwrap();
    }

    /// Everything that the user sees as a message, oldest first.
    async fn messages(&self) -> Vec<String> {
        let agent = self.agent;
        let entries = self.hub.read(move |connection| transcript(connection, agent, None, 100)).await;
        let messages = entries.into_iter().rev().filter(|entry| entry.kind == "message");
        messages.map(|entry| entry.content.get("text").unwrap().as_str().unwrap().to_owned()).collect()
    }
}

async fn confirm(runner: &mut Runner) -> StartTurn {
    let (command, start) = next_start(runner).await;
    runner.done(command, &TurnStarted { session: Some("session-1".into()) }).await;
    start
}

#[tokio::test]
async fn the_user_is_asked_and_messages_wait() {
    let mut limited = limited(false).await;
    let shown = load(&limited.hub, limited.agent).await;
    let limit = shown.usage_limit.unwrap();
    assert_eq!((shown.activity, limit.waiting), (Activity::UsageLimit, false));
    assert_eq!((limit.harness.as_str(), limit.resets_at_ms), ("claude", Some(HOUR_MS)));
    assert_eq!(limit.turn, limited.turn);
    say(&limited.hub, limited.agent, "second").await;
    limited.clock.advance(2 * HOUR);
    assert_eq!(limited.step().await, None, "nobody chose to wait");
    assert_eq!(limited.runner.pending().await, []);
}

#[tokio::test]
async fn after_waiting_it_gets_the_same_message_once() {
    let mut limited = limited(false).await;
    say(&limited.hub, limited.agent, "second").await;
    limited.choose(LimitChoice::Wait).await.unwrap();
    assert_eq!(limited.activity().await, Activity::WaitingForReset);
    let at = limited.step().await.unwrap();
    assert!((HOUR_MS..HOUR_MS + 120_000).contains(&at), "{at}");
    assert_eq!(limited.runner.pending().await, []);
    limited.clock.advance(HOUR);
    assert_eq!(limited.step().await, Some(at), "clocks differ, so not at once");

    limited.clock.advance(HOUR);
    assert_eq!(limited.step().await, None);
    assert_eq!(limited.step().await, None);
    let start = confirm(&mut limited.runner).await;
    assert_eq!((start.message.text.as_str(), start.handover), ("first", false));
    assert_eq!(start.session.as_deref(), Some("session-1"));
    assert_eq!(limited.activity().await, Activity::Working);
    assert_eq!(limited.runner.pending().await, []);
    end(&mut limited.runner, start.turn, Outcome::Finished).await;
    assert_eq!(confirm(&mut limited.runner).await.message.text, "second");
    assert_eq!(limited.messages().await, ["first", "second"]);
}

#[tokio::test]
async fn work_that_had_begun_goes_on_instead_of_starting_again() {
    let mut limited = limited(true).await;
    say(&limited.hub, limited.agent, "second").await;
    limited.choose(LimitChoice::TryNow).await.unwrap();
    let start = confirm(&mut limited.runner).await;
    assert_eq!(start.message.text, "Continue.");
    // Nothing happened before the next limit, so this isn't a third message.
    end(&mut limited.runner, start.turn, limit(None)).await;
    assert_eq!(limited.activity().await, Activity::UsageLimit, "asked again");
    limited.choose(LimitChoice::TryNow).await.unwrap();
    let start = confirm(&mut limited.runner).await;
    assert_eq!(start.message.text, "Continue.");
    end(&mut limited.runner, start.turn, Outcome::Finished).await;
    confirm(&mut limited.runner).await;
    assert_eq!(limited.messages().await, ["first", "Continue.", "second"]);
}

#[tokio::test]
async fn waiting_can_be_cancelled() {
    let mut limited = limited(false).await;
    limited.choose(LimitChoice::Wait).await.unwrap();
    limited.choose(LimitChoice::StopWaiting).await.unwrap();
    limited.clock.advance(2 * HOUR);
    assert_eq!(limited.step().await, None);
    assert_eq!(limited.activity().await, Activity::UsageLimit);

    limited.choose(LimitChoice::Wait).await.unwrap();
    say(&limited.hub, limited.agent, "second").await;
    let agent = limited.agent;
    limited.hub.write(move |tx| stop_agent(tx, Caller::User, agent)).await.unwrap();
    limited.step().await;
    assert_eq!(confirm(&mut limited.runner).await.message.text, "second", "the first one was given up");
    assert_eq!(limited.choose(LimitChoice::TryNow).await, Err("no_usage_limit"));
}

#[tokio::test]
async fn it_does_not_wait_for_an_unknown_time() {
    let mut limited = limited(false).await;
    limited.choose(LimitChoice::TryNow).await.unwrap();
    let start = confirm(&mut limited.runner).await;
    end(&mut limited.runner, start.turn, limit(None)).await;
    assert_eq!(limited.choose(LimitChoice::Wait).await, Err("reset_unknown"));
    assert_eq!(limited.activity().await, Activity::UsageLimit);
}

#[tokio::test]
async fn another_harness_goes_on_at_once() {
    let mut limited = limited(false).await;
    limited.choose(LimitChoice::Wait).await.unwrap();
    limited.switch("codex").await;
    let start = confirm(&mut limited.runner).await;
    assert_eq!((start.harness.as_str(), start.message.text.as_str()), ("codex", "first"));
    assert!(!start.handover, "it has nothing to read besides the message itself");
    limited.clock.advance(2 * HOUR);
    assert_eq!(limited.step().await, None);
    assert_eq!(limited.runner.pending().await, []);
    assert_eq!(limited.messages().await, ["first"]);
}

#[tokio::test]
async fn a_harness_that_was_chosen_during_the_turn_goes_on_without_a_question() {
    let clock = Clock::stopped_at(Timestamp::UNIX_EPOCH);
    let hub = hub_at(clock.clone());
    let (agent, mut runner, turn) = working_agent(&hub).await;
    reply(&mut runner, turn).await;
    let limited = Limited { hub, clock, agent, runner, turn };
    limited.switch("codex").await;
    let Limited { mut runner, hub, .. } = limited;
    end(&mut runner, turn, limit(None)).await;
    let start = confirm(&mut runner).await;
    assert_eq!((start.harness.as_str(), start.handover), ("codex", true));
    assert_eq!(start.message.text, "Continue.");
    assert_eq!(load(&hub, agent).await.usage_limit, None);
}

#[tokio::test]
async fn a_limit_before_the_message_arrived_loses_nothing() {
    let hub = hub_at(Clock::default());
    let (agent, mut runner) = ready_agent(&hub).await;
    say(&hub, agent, "first").await;
    let (command, _) = next_start(&mut runner).await;
    runner.fail(command, "usage_limit").await;
    assert_eq!(load(&hub, agent).await.activity, Activity::UsageLimit);
    hub.write(move |tx| answer_limit(tx, Caller::User, agent, LimitChoice::TryNow)).await.unwrap();
    start(&mut runner, "first").await;
    let entries = hub.read(move |connection| transcript(connection, agent, None, 100)).await;
    assert_eq!(entries.len(), 1);
}

#[tokio::test]
async fn a_message_into_the_interrupted_turn_waits_too() {
    let clock = Clock::stopped_at(Timestamp::UNIX_EPOCH);
    let hub = hub_at(clock);
    let (agent, mut runner, turn) = working_agent(&hub).await;
    send(&hub, Caller::User, agent, "also", Delivery::ThisTurn).await.unwrap();
    end(&mut runner, turn, limit(None)).await;
    assert_eq!(load(&hub, agent).await.waiting_messages, 1);
}

#[tokio::test]
async fn stopping_a_turn_leaves_nothing_to_choose() {
    let hub = hub_at(Clock::default());
    let (agent, mut runner, turn) = working_agent(&hub).await;
    hub.write(move |tx| stop_agent(tx, Caller::User, agent)).await.unwrap();
    end(&mut runner, turn, limit(Some(1))).await;
    let shown = load(&hub, agent).await;
    assert_eq!((shown.activity, shown.usage_limit), (Activity::Idle, None));
}

#[tokio::test]
async fn it_does_not_get_around_a_paused_project() {
    let mut limited = limited(false).await;
    let (agent, project) = (limited.agent, ProjectId::generate());
    let limits = |paused| huxflux_agents::Limits { paused, ..Default::default() };
    limited.hub.write(move |tx| set_role(tx, agent, Role::Worker, Some(project))).await.unwrap();
    limited.hub.write(move |tx| set_limits(tx, project, limits(true))).await.unwrap();
    limited.choose(LimitChoice::TryNow).await.unwrap();
    assert_eq!(limited.runner.pending().await, []);
    limited.hub.write(move |tx| set_limits(tx, project, limits(false))).await.unwrap();
    assert_eq!(confirm(&mut limited.runner).await.message.text, "first");
}

#[tokio::test]
async fn only_the_user_chooses() {
    let limited = limited(false).await;
    let agent = as_agent(limited.agent);
    assert_eq!(limited.choose_as(agent, LimitChoice::TryNow).await, Err("user_only"));
    let id = limited.agent;
    assert!(limited.hub.read(move |connection| is_active(connection, id)).await);
}

#[tokio::test]
async fn a_restarted_hub_still_continues_once() {
    let limited = limited(false).await;
    limited.choose(LimitChoice::Wait).await.unwrap();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("hub.db");
    let copy = path.to_str().unwrap().to_owned();
    let copy = move |connection: &rusqlite::Connection| {
        let from = PathBuf::from(connection.path().unwrap());
        let other = rusqlite::Connection::open(&from)?;
        other.execute("VACUUM INTO ?1", [copy])?;
        Ok(from.with_file_name("hub.key"))
    };
    let key = limited.hub.read(copy).await;
    tokio::fs::copy(key, path.with_file_name("hub.key")).await.unwrap();

    // The limit was reset while the hub was off.
    let clock = Clock::stopped_at(Timestamp::from_millisecond(2 * HOUR_MS).unwrap());
    for _ in 0..2 {
        let (store, service) = Store::open_with_clock(&path, &migrations(), clock.clone()).unwrap();
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let hub = Supervisor::new(HOUR).with(service).with(UsageService { store: store.clone() });
        let running = tokio::spawn(hub.run(async { drop(stopped.await) }));
        let turns = async || {
            let sql = "SELECT count(*) FROM agents_turns";
            let count = store.read(move |c| Ok(c.query_row(sql, [], |row| row.get::<_, u32>(0))?)).await;
            count.unwrap()
        };
        tokio::time::timeout(Duration::from_secs(20), async {
            while turns().await < 2 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        UsageService { store: store.clone() }.step().await.unwrap();
        assert_eq!(turns().await, 2, "the first and one more");
        stop.send(()).unwrap();
        running.await.unwrap().unwrap();
    }
}
