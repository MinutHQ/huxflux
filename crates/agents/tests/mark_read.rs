//! What makes a chat unread, and how every device agrees about it.

use crate::support::{
    as_agent, end, hub, lead, load, new_agent, next_start, open, reading, ready_agent, say, seen, start,
    talk, working_agent,
};
use huxflux_agents::{
    Entry, NewCopy, Reading, answer_question, copy_agent, create_agent, go_back, mark_read, readings,
    stop_agent, transcript,
};
use huxflux_kernel::{AgentId, EntryId, ProjectId, RequestId, TurnId};
use huxflux_policy::{Action, Attempted, Caller::User, Level, Scope, set_level, waiting_requests};
use huxflux_protocol::{ANSWER, Failure, Outcome, TURN_ASKED, TURN_ENTRY, TurnAsked, TurnEntry};
use huxflux_testkit::{Hub, Runner};
use huxflux_tools::{Role, set_role};
use serde_json::{Value, json};

const CHANGED: &str = "agent.reading_changed";

async fn write(runner: &mut Runner, turn: TurnId, text: &str) {
    let content = json!({ "text": text });
    let entry = TurnEntry { turn, id: EntryId::generate(), kind: "text".into(), content };
    runner.say(TURN_ENTRY, &entry).await;
}

async fn ask(runner: &mut Runner, turn: TurnId) -> RequestId {
    let question = RequestId::generate();
    let content = json!({ "kind": "permission", "choices": [{ "optionId": "a" }] });
    runner.say(TURN_ASKED, &TurnAsked { turn, question, content }).await;
    question
}

fn failed() -> Outcome {
    Outcome::Failed(Failure { code: "x".into(), message: "Out of memory".into() })
}

/// Where an app would continue.
async fn new_entries(hub: &Hub, id: AgentId) -> Vec<String> {
    let read_to = reading(hub, id).await.read_to;
    let mut entries = hub.read(move |connection| transcript(connection, id, None, 100)).await;
    entries.reverse();
    let is_new = |entry: &&Entry| entry.seq > read_to;
    let text = |entry: &Entry| entry.content.get("text").and_then(Value::as_str).unwrap().into();
    entries.iter().filter(is_new).map(text).collect()
}

#[tokio::test]
async fn a_finished_turn_is_unread_until_the_chat_is_opened() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    write(&mut runner, turn, "Working on it").await;
    assert_eq!(reading(&hub, agent).await, Reading::default(), "neither the user's words nor each line");
    end(&mut runner, turn, Outcome::Finished).await;
    assert!(reading(&hub, agent).await.unread);
    open(&hub, agent).await;
    let read = reading(&hub, agent).await;
    assert!(!read.unread && !read.has_news && read.read_to > 0);
    assert_eq!(new_entries(&hub, agent).await, [""; 0]);

    talk(&hub, &mut runner, agent, "more").await;
    assert!(reading(&hub, agent).await.unread);
    assert_eq!(new_entries(&hub, agent).await, ["more", "reply to more"]);
}

#[tokio::test]
async fn a_failure_and_a_question_are_unread_but_not_what_the_user_stopped() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    let question = ask(&mut runner, turn).await;
    assert!(reading(&hub, agent).await.unread);
    open(&hub, agent).await;
    assert!(!reading(&hub, agent).await.unread, "although it still waits");
    ask(&mut runner, turn).await;
    assert!(reading(&hub, agent).await.unread, "the second one is new");
    open(&hub, agent).await;
    hub.write(move |tx| answer_question(tx, User, question, json!({ "choice": "a" }))).await.unwrap();
    assert!(!reading(&hub, agent).await.unread);
    let third = ask(&mut runner, turn).await;
    assert!(reading(&hub, agent).await.unread);
    hub.write(move |tx| answer_question(tx, User, third, json!({ "choice": "a" }))).await.unwrap();
    assert!(!reading(&hub, agent).await.unread, "nothing waits any more");
    for _ in 0..2 {
        runner.expect::<Value>(ANSWER).await;
    }

    end(&mut runner, turn, failed()).await;
    assert!(reading(&hub, agent).await.unread);
    open(&hub, agent).await;

    say(&hub, agent, "again").await;
    let turn = start(&mut runner, "again").await;
    hub.write(move |tx| stop_agent(tx, User, agent)).await.unwrap();
    end(&mut runner, turn, Outcome::Stopped).await;
    assert!(!reading(&hub, agent).await.unread);
}

#[tokio::test]
async fn a_request_for_permission_is_unread_until_the_chat_is_opened() {
    let hub = hub();
    let (agent, _runner) = ready_agent(&hub).await;
    let caller = lead(&hub, agent).await;
    let machine = load(&hub, agent).await.machine;
    let asks = |name: &'static str| {
        hub.write(move |tx| {
            set_level(tx, User, Scope::Default, Action::StartWorker, Some(Level::Ask))?;
            create_agent(tx, caller, new_agent(machine, name))
        })
    };
    assert!(matches!(asks("one").await.unwrap(), Attempted::NotAllowed(_)));
    assert!(reading(&hub, agent).await.unread);
    assert!(hub.read(readings).await[&agent].unread, "the list says the same");
    open(&hub, agent).await;
    assert!(!reading(&hub, agent).await.unread);
    assert_eq!(hub.read(waiting_requests).await.len(), 1, "it still waits");
    assert!(matches!(asks("two").await.unwrap(), Attempted::NotAllowed(_)));
    assert!(reading(&hub, agent).await.unread);
}

#[tokio::test]
async fn what_came_after_the_newest_entry_on_the_screen_stays_unread() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    write(&mut runner, turn, "Done").await;
    let shown = seen(&hub).await;
    // The turn ends while the device's message is on its way.
    end(&mut runner, turn, Outcome::Finished).await;
    hub.write(move |tx| mark_read(tx, User, agent, shown)).await.unwrap();
    let now = reading(&hub, agent).await;
    assert!(now.unread);
    assert_eq!((now.read_to, new_entries(&hub, agent).await.len()), (shown, 0));

    let newest = hub.read(move |connection| transcript(connection, agent, None, 1)).await[0].seq;
    hub.write(move |tx| mark_read(tx, User, agent, newest)).await.unwrap();
    assert!(reading(&hub, agent).await.unread, "the end is newer than the last entry");
}

#[tokio::test]
async fn two_devices_agree_in_whatever_order_they_say_it() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    talk(&hub, &mut runner, agent, "one").await;
    let early = seen(&hub).await;
    talk(&hub, &mut runner, agent, "two").await;
    let late = seen(&hub).await;
    let mark = |to| hub.write(move |tx| mark_read(tx, User, agent, to));
    let (phone, laptop, again) = tokio::join!(mark(late), mark(early), mark(late));
    assert!(phone.is_ok() && laptop.is_ok() && again.is_ok());
    let now = reading(&hub, agent).await;
    assert_eq!((now.unread, now.read_to), (false, late));
    let told = |events: Vec<String>| events.into_iter().filter(|kind| kind == CHANGED).count();
    assert_eq!(told(hub.events_about(&format!("agent:{agent}")).await), 1, "nothing changed after the first");

    // Nobody can read what hasn't happened yet.
    mark(u64::MAX).await.unwrap();
    talk(&hub, &mut runner, agent, "three").await;
    assert!(reading(&hub, agent).await.unread);
}

#[tokio::test]
async fn only_the_leader_of_a_project_is_unread() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    let project = Some(ProjectId::generate());
    let role = |role| hub.write(move |tx| set_role(tx, agent, role, project));
    role(Role::Worker).await.unwrap();
    end(&mut runner, turn, Outcome::Finished).await;
    let now = reading(&hub, agent).await;
    assert_eq!((now.unread, now.has_news), (false, true));
    assert!(!hub.read(readings).await[&agent].unread);
    role(Role::Leader).await.unwrap();
    assert!(reading(&hub, agent).await.unread && hub.read(readings).await[&agent].unread);
}

#[tokio::test]
async fn going_back_leaves_nothing_unread() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    talk(&hub, &mut runner, agent, "one").await;
    let (second, _) = talk(&hub, &mut runner, agent, "two").await;
    hub.write(move |tx| go_back(tx, User, agent, second, false)).await.unwrap();
    assert!(!reading(&hub, agent).await.unread);
    talk(&hub, &mut runner, agent, "other").await;
    assert_eq!(new_entries(&hub, agent).await, ["other", "reply to other"]);
}

#[tokio::test]
async fn a_copy_starts_as_read() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    talk(&hub, &mut runner, agent, "one").await;
    let copy = hub.write(move |tx| copy_agent(tx, User, agent, NewCopy::default())).await.unwrap();
    assert!(!reading(&hub, copy).await.unread);
    assert_eq!(new_entries(&hub, copy).await, [""; 0]);
    assert!(reading(&hub, agent).await.unread, "the original is a chat of its own");
}

#[tokio::test]
async fn only_the_user_reads() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    say(&hub, agent, "one").await;
    let (_, _start) = next_start(&mut runner).await;
    let refused = hub.write(move |tx| mark_read(tx, as_agent(agent), agent, 1)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    let unknown = hub.write(|tx| mark_read(tx, User, AgentId::generate(), 1)).await;
    assert_eq!(unknown.unwrap_err().code(), "agent_not_found");
}
