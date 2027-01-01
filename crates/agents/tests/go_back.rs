use crate::support::{
    activity, as_agent, end, hub, load, next_start, ready_agent, said, say, start, talk, working_agent,
};
use huxflux_agents::{
    Activity, LimitChoice, answer_limit, change_harness, go_back, points, turn_result, user_message, versions,
};
use huxflux_kernel::{AgentId, EntryId, VersionId};
use huxflux_machines::machines;
use huxflux_policy::Caller;
use huxflux_protocol::{
    FORK_FAILED, Outcome, RESTORE_FILES, RestoreFiles, StartTurn, TURN_SAVED, TurnSaved, TurnStarted,
};
use huxflux_testkit::Hub;

async fn go(hub: &Hub, id: AgentId, to: EntryId, files: bool) -> Result<Option<VersionId>, &'static str> {
    let went = hub.write(move |tx| go_back(tx, Caller::User, id, to, files)).await;
    went.map_err(|error| error.code())
}

/// How a turn starts: the session, where in it, and whether everything else is handed over.
fn shape(start: &StartTurn) -> (Option<&str>, Option<&str>, bool) {
    (start.session.as_deref(), start.fork_at.as_deref(), start.handover)
}

#[tokio::test]
async fn what_was_said_since_leaves_the_conversation() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let (first, _) = talk(&hub, &mut runner, agent, "one").await;
    let (second, _) = talk(&hub, &mut runner, agent, "two").await;
    talk(&hub, &mut runner, agent, "three").await;
    let listed = hub.read(move |connection| points(connection, agent)).await;
    assert_eq!(listed.iter().map(|point| point.message).take(2).collect::<Vec<_>>(), [first, second]);

    let left = go(&hub, agent, second, false).await.unwrap().unwrap();
    assert_eq!(said(&hub, agent).await, ["one", "reply to one"]);
    let newest = hub.read(move |connection| turn_result(connection, agent)).await.unwrap();
    assert_eq!(newest.reply.as_deref(), Some("reply to one"));
    let evidence = hub.read(move |connection| user_message(connection, agent, "two")).await;
    assert_eq!(evidence, None, "it no longer allows anything");
    assert_eq!(hub.read(move |connection| points(connection, agent)).await.len(), 1);
    let kept = hub.read(move |connection| versions(connection, agent)).await;
    assert_eq!(
        kept.iter().map(|version| (version.id, version.turns, version.files)).collect::<Vec<_>>(),
        [(left, 3, false)]
    );

    let (_, start) = talk(&hub, &mut runner, agent, "other").await;
    assert_eq!(shape(&start), (Some("session of one"), Some("after one"), false));
    assert_eq!(said(&hub, agent).await, ["one", "reply to one", "other", "reply to other"]);
    let (_, start) = talk(&hub, &mut runner, agent, "more").await;
    assert_eq!(shape(&start), (Some("session of other"), None, false));
    assert_eq!(go(&hub, agent, second, false).await, Err("not_a_point"), "it is in the other version");
}

#[tokio::test]
async fn before_the_first_message_everything_starts_anew() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let (first, _) = talk(&hub, &mut runner, agent, "one").await;
    go(&hub, agent, first, false).await.unwrap();
    assert_eq!(said(&hub, agent).await, Vec::<String>::new());
    let (_, start) = talk(&hub, &mut runner, agent, "again").await;
    assert_eq!(shape(&start), (None, None, false));
}

#[tokio::test]
async fn without_a_moment_to_go_on_from_the_history_is_handed_over() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    end(&mut runner, turn, Outcome::Finished).await;
    let (second, _) = talk(&hub, &mut runner, agent, "two").await;
    go(&hub, agent, second, false).await.unwrap();
    let (_, start) = talk(&hub, &mut runner, agent, "other").await;
    assert_eq!(shape(&start), (None, None, true));
}

#[tokio::test]
async fn a_harness_that_cannot_go_on_from_there_gets_the_history() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    talk(&hub, &mut runner, agent, "one").await;
    let (second, _) = talk(&hub, &mut runner, agent, "two").await;
    go(&hub, agent, second, false).await.unwrap();
    say(&hub, agent, "other").await;
    let (command, tried) = next_start(&mut runner).await;
    assert_eq!(tried.fork_at.as_deref(), Some("after one"));
    runner.fail(command, FORK_FAILED).await;
    let (command, start) = next_start(&mut runner).await;
    assert_eq!((start.turn, start.message.text.as_str()), (tried.turn, "other"));
    assert_eq!(shape(&start), (None, None, true));
    runner.done(command, &TurnStarted { session: Some("new".into()) }).await;
    assert_eq!(activity(&hub, agent).await, Activity::Working);
}

#[tokio::test]
async fn another_harness_is_not_affected_if_it_knows_nothing_too_much() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    talk(&hub, &mut runner, agent, "one").await;
    let switch = async |harness: &'static str| {
        hub.write(move |tx| change_harness(tx, Caller::User, agent, (harness, None), [].into()))
            .await
            .unwrap();
    };
    switch("codex").await;
    let (second, _) = talk(&hub, &mut runner, agent, "two").await;
    switch("claude").await;
    go(&hub, agent, second, false).await.unwrap();
    let (_, start) = talk(&hub, &mut runner, agent, "three").await;
    assert_eq!(shape(&start), (Some("session of one"), None, false));
}

#[tokio::test]
async fn the_conversation_waits_for_the_files() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    talk(&hub, &mut runner, agent, "one").await;
    let (second, old) = talk(&hub, &mut runner, agent, "two").await;
    let left = go(&hub, agent, second, true).await.unwrap().unwrap();
    assert_eq!(activity(&hub, agent).await, Activity::GoingBack);
    say(&hub, agent, "next").await;
    assert_eq!(said(&hub, agent).await.len(), 4);
    assert_eq!(go(&hub, agent, second, false).await, Err("going_back"));

    let (command, restore) = runner.expect::<RestoreFiles>(RESTORE_FILES).await;
    let expected = RestoreFiles {
        workspace: load(&hub, agent).await.workspace,
        saved: old.turn.to_string(),
        keep_as: left.to_string(),
    };
    assert_eq!(restore, expected);
    assert_eq!(runner.pending().await.len(), 0, "nothing starts in the meantime");
    runner.done(command, &()).await;
    assert_eq!(said(&hub, agent).await, ["one", "reply to one"]);
    start(&mut runner, "next").await;
    let kept = hub.read(move |connection| versions(connection, agent)).await;
    assert!(kept.iter().all(|version| version.id == left && version.files));
}

#[tokio::test]
async fn nothing_changes_if_the_files_could_not() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let (first, _) = talk(&hub, &mut runner, agent, "one").await;
    go(&hub, agent, first, true).await.unwrap();
    say(&hub, agent, "next").await;
    let (command, _) = runner.expect::<RestoreFiles>(RESTORE_FILES).await;
    runner.fail(command, "file_in_the_way").await;
    assert_eq!(said(&hub, agent).await, ["one", "reply to one"]);
    assert_eq!(hub.read(move |connection| versions(connection, agent)).await, []);
    let events = hub.events_about(&format!("agent:{agent}")).await;
    assert!(events.contains(&"agent.going_back_failed".to_owned()), "{events:?}");
    let (_, start) = next_start(&mut runner).await;
    assert_eq!(shape(&start), (Some("session of one"), None, false));
}

#[tokio::test]
async fn the_files_can_only_go_back_if_they_were_kept_and_the_machine_is_there() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    let point = hub.read(move |connection| points(connection, agent)).await;
    let first = point.first().unwrap().message;
    assert_eq!(go(&hub, agent, first, false).await, Err("turn_running"));
    end(&mut runner, turn, Outcome::Finished).await;
    assert_eq!(go(&hub, agent, first, true).await, Err("no_saved_files"));
    let (second, _) = talk(&hub, &mut runner, agent, "two").await;
    drop(runner);
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while hub.read(machines).await.iter().any(|machine| machine.connected) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(go(&hub, agent, second, true).await, Err("machine_offline"));
    assert!(go(&hub, agent, second, false).await.is_ok(), "the conversation alone needs no machine");
}

#[tokio::test]
async fn a_machine_can_only_say_this_about_its_own_turns() {
    let hub = hub();
    let (agent, _runner, turn) = working_agent(&hub).await;
    let other = hub.pair().await;
    let mut other = hub.connect(other).await;
    other.say(TURN_SAVED, &TurnSaved { turn }).await;
    let listed = hub.read(move |connection| points(connection, agent)).await;
    assert!(listed.iter().all(|point| !point.files));
}

#[tokio::test]
async fn going_back_gives_up_what_a_limit_interrupted() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    talk(&hub, &mut runner, agent, "one").await;
    let second = say(&hub, agent, "two").await;
    let turn = start(&mut runner, "two").await;
    end(&mut runner, turn, Outcome::UsageLimit { message: String::new(), resets_at_ms: None }).await;
    say(&hub, agent, "next").await;
    go(&hub, agent, second, false).await.unwrap();
    assert!(load(&hub, agent).await.usage_limit.is_none());
    start(&mut runner, "next").await;
    let again = hub.write(move |tx| answer_limit(tx, Caller::User, agent, LimitChoice::TryNow)).await;
    assert_eq!(again.unwrap_err().code(), "no_usage_limit");
}

#[tokio::test]
async fn only_the_user_can_go_back() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let (first, _) = talk(&hub, &mut runner, agent, "one").await;
    let refused = hub.write(move |tx| go_back(tx, as_agent(agent), agent, first, false)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    assert_eq!(go(&hub, agent, EntryId::generate(), false).await, Err("not_a_point"));
    assert_eq!(go(&hub, AgentId::generate(), first, false).await, Err("agent_not_found"));
}
