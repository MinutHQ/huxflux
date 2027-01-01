//! Random orders of what a user, an agent and a machine can do.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use crate::support::{end, hub, load, ready_agent, send};
use huxflux_agents::{
    Activity, Delivery, LimitChoice, UsageService, answer_limit, answer_question, cancel_message,
    change_harness, go_back, open_questions, open_version, points, stop_agent, versions, waiting_messages,
};
use huxflux_kernel::{AgentId, CommandId, RequestId, TurnId};
use huxflux_policy::Caller;
use huxflux_protocol::{
    ANSWER, FORK_FAILED, Outcome, RESTORE_FILES, RUNNING, RunnerCommand, Running, SEND_INPUT, START_TURN,
    STOP_TURN, SendInput, StartTurn, StopTurn, TURN_ASKED, TURN_CURSOR, TURN_SAVED, TurnAsked, TurnCursor,
    TurnSaved, TurnStarted,
};
use huxflux_testkit::{Hub, Runner};

/// A machine that behaves, except that it may fail to start turns, lose its connection or restart.
struct Machine {
    runner: Runner,
    turn: Option<TurnId>,
    todo: VecDeque<RunnerCommand>,
    handled: HashSet<CommandId>,
    /// What the harness got to read.
    received: Vec<String>,
    /// The message that the running turn is about.
    first: String,
    /// What a usage limit interrupted. It is tried again, unless the user gives it up.
    interrupted: HashSet<String>,
}

fn content<T: serde::de::DeserializeOwned>(command: RunnerCommand) -> T {
    serde_json::from_value(command.data).unwrap()
}

impl Machine {
    async fn reconnect(&mut self, hub: &Hub) {
        self.runner.reconnect(hub).await;
        self.todo.clear();
        self.runner.say(RUNNING, &Running { turns: self.turn.into_iter().collect() }).await;
    }

    async fn work(&mut self, can_start: bool) {
        self.todo.extend(self.runner.pending().await);
        let Some(command) = self.todo.pop_front() else { return };
        let id = command.id;
        assert!(self.handled.insert(id), "sent again without a reconnect");
        match command.kind.as_str() {
            RESTORE_FILES if !can_start => self.runner.fail(id, "file_in_the_way").await,
            RESTORE_FILES => {
                assert_eq!(self.turn, None, "the files change while the agent works");
                self.runner.done(id, &()).await;
            }
            START_TURN if !can_start && command.data.get("fork_at").is_some_and(|at| !at.is_null()) => {
                self.runner.fail(id, FORK_FAILED).await;
            }
            START_TURN if !can_start => self.runner.fail(id, "harness_missing").await,
            START_TURN => {
                let start: StartTurn = content(command);
                assert_eq!(self.turn.replace(start.turn), None, "two turns at once");
                self.first.clone_from(&start.message.text);
                self.received.push(start.message.text);
                self.runner.say(TURN_SAVED, &TurnSaved { turn: start.turn }).await;
                self.runner.done(id, &TurnStarted { session: Some(start.turn.to_string()) }).await;
            }
            SEND_INPUT => {
                let input: SendInput = content(command);
                if self.turn == Some(input.turn) {
                    self.received.push(input.message.text);
                    self.runner.done(id, &()).await;
                } else {
                    self.runner.fail(id, "turn_ended").await;
                }
            }
            STOP_TURN => {
                let stop: StopTurn = content(command);
                if self.turn == Some(stop.turn) {
                    self.runner.done(id, &()).await;
                    self.end(Outcome::Stopped).await;
                } else {
                    self.runner.fail(id, "not_running").await;
                }
            }
            ANSWER => self.runner.done(id, &()).await,
            other => panic!("{other}"),
        }
    }

    async fn end(&mut self, outcome: Outcome) {
        if let Some(turn) = self.turn.take() {
            self.runner.say(TURN_CURSOR, &TurnCursor { turn, cursor: "end".into() }).await;
            end(&mut self.runner, turn, outcome).await;
        }
    }

    async fn reach_limit(&mut self, resets_at_ms: Option<i64>) {
        if self.turn.is_some() {
            self.received.retain(|text| *text != self.first);
            self.interrupted.insert(self.first.clone());
            self.end(Outcome::UsageLimit { message: String::new(), resets_at_ms }).await;
        }
    }

    async fn ask(&mut self) {
        if let Some(turn) = self.turn {
            let asked = TurnAsked { turn, question: RequestId::generate(), content: true.into() };
            self.runner.say(TURN_ASKED, &asked).await;
        }
    }
}

async fn check(hub: &Hub, agent: AgentId, machine: &Machine, trace: &str) {
    let shown = load(hub, agent).await;
    if shown.activity == Activity::Idle {
        assert_eq!(shown.waiting_messages, 0, "messages wait although nothing runs, {trace}");
        assert_eq!(machine.turn, None, "shown as idle while it is working, {trace}");
    }
}

async fn user_acts(hub: &Hub, agent: AgentId, random: &mut fastrand::Rng, sent: &mut Vec<String>) {
    match random.u8(..13) {
        0..=3 => {
            let delivery = if random.bool() { Delivery::NextTurn } else { Delivery::ThisTurn };
            let mark = if delivery == Delivery::NextTurn { "next" } else { "this" };
            let text = format!("{mark} {:03}", sent.len());
            send(hub, Caller::User, agent, &text, delivery).await.unwrap();
            sent.push(text);
        }
        4 => hub.write(move |tx| stop_agent(tx, Caller::User, agent)).await.unwrap(),
        5 => {
            let harness = if random.bool() { "claude" } else { "codex" };
            let change = move |tx: &mut huxflux_store::Tx<'_>| {
                change_harness(tx, Caller::User, agent, (harness, None), BTreeMap::new())
            };
            hub.write(change).await.unwrap();
        }
        6 => {
            let waiting = hub.read(move |connection| waiting_messages(connection, agent)).await;
            if let Some(message) = waiting.into_iter().find(|message| message.turn.is_none()) {
                hub.write(move |tx| cancel_message(tx, Caller::User, message.id)).await.unwrap();
            }
        }
        11 | 12 => travel(hub, agent, random).await,
        7 | 8 => {
            let choice = if random.bool() { LimitChoice::Wait } else { LimitChoice::TryNow };
            // Often there is no limit to choose for.
            drop(hub.write(move |tx| answer_limit(tx, Caller::User, agent, choice)).await);
            UsageService { store: hub.store.clone() }.step().await.unwrap();
        }
        _ => {
            let open = hub.read(move |connection| open_questions(connection, agent)).await;
            if let Some(question) = open.into_iter().next()
                && load(hub, agent).await.activity == Activity::WaitingForUser
            {
                hub.write(move |tx| answer_question(tx, Caller::User, question.id, true.into()))
                    .await
                    .unwrap();
            }
        }
    }
}

async fn travel(hub: &Hub, agent: AgentId, random: &mut fastrand::Rng) {
    let points = hub.read(move |connection| points(connection, agent)).await;
    let versions = hub.read(move |connection| versions(connection, agent)).await;
    let (point, version, files) = (random.choice(points), random.choice(versions), random.bool());
    // Often refused, such as while the agent works.
    if let Some(version) = version.filter(|_| random.bool()) {
        drop(hub.write(move |tx| open_version(tx, Caller::User, agent, version.id, files)).await);
    } else if let Some(point) = point {
        drop(hub.write(move |tx| go_back(tx, Caller::User, agent, point.message, files)).await);
    }
}

async fn play(seed: u64) {
    let mut random = fastrand::Rng::with_seed(seed);
    let hub = hub();
    let (agent, runner) = ready_agent(&hub).await;
    let mut machine = Machine {
        runner,
        turn: None,
        todo: VecDeque::new(),
        handled: HashSet::new(),
        received: vec![],
        first: String::new(),
        interrupted: HashSet::new(),
    };
    let (mut sent, mut trace) = (Vec::new(), format!("seed {seed}:"));
    for _ in 0..50 {
        let step = random.u8(..16);
        trace.push_str(&step.to_string());
        trace.push(' ');
        match step {
            0..=4 => user_acts(&hub, agent, &mut random, &mut sent).await,
            5..=8 => machine.work(random.u8(..8) > 0).await,
            9 | 10 => machine.end(Outcome::Finished).await,
            11 => machine.ask().await,
            12 => machine.reconnect(&hub).await,
            13 => machine.reach_limit(random.bool().then_some(0)).await,
            _ => {
                machine.turn = None;
                machine.reconnect(&hub).await;
            }
        }
        check(&hub, agent, &machine, &trace).await;
    }

    for _ in 0..200 {
        if load(&hub, agent).await.activity == Activity::Idle {
            break;
        }
        let try_now =
            move |tx: &mut huxflux_store::Tx<'_>| answer_limit(tx, Caller::User, agent, LimitChoice::TryNow);
        drop(hub.write(try_now).await);
        machine.work(true).await;
        machine.end(Outcome::Finished).await;
    }
    check(&hub, agent, &machine, &trace).await;
    let states: HashMap<String, String> = hub
        .read(|connection| {
            let mut statement = connection.prepare("SELECT text, state FROM agents_messages")?;
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
        .await;
    for text in &sent {
        let times = machine.received.iter().filter(|received| *received == text).count();
        let state = states.get(text).map(String::as_str);
        let given_up = machine.interrupted.contains(text) && times == 0;
        let expected = if times == 1 || given_up { &["delivered"][..] } else { &["cancelled", "failed"] };
        assert!(
            times <= 1 && state.is_some_and(|state| expected.contains(&state)),
            "{text} {times} {state:?} {trace}"
        );
    }
    let queued: Vec<_> = machine.received.iter().filter(|text| text.starts_with("next")).collect();
    assert!(queued.is_sorted(), "out of order: {queued:?}, {trace}");
}

/// In parts, so that they run next to each other.
macro_rules! no_message_is_lost_repeated_or_forgotten {
    ($($name:ident: $seeds:expr,)*) => {
        $(#[tokio::test]
        async fn $name() {
            for seed in $seeds {
                play(seed).await;
            }
        })*
    };
}

no_message_is_lost_repeated_or_forgotten! {
    no_message_is_lost_repeated_or_forgotten_1: 0..38,
    no_message_is_lost_repeated_or_forgotten_2: 38..76,
    no_message_is_lost_repeated_or_forgotten_3: 76..113,
    no_message_is_lost_repeated_or_forgotten_4: 113..150,
}
