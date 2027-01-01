use std::time::Duration;

use crate::support::{Team, User, caller, merged, new_project, react, run, say, worker};
use huxflux_agents::{USAGE_LIMIT, cancel_message, mark_read, mark_unread, reading, waiting_messages};
use huxflux_kernel::{CommandId, RequestId, Service};
use huxflux_projects::{
    Attention, ProjectChange, ProjectLeader, ProjectsService, change_project, create_project, projects,
};
use huxflux_protocol::{
    Failure, GatesDone, Outcome, TURN_ASKED, TURN_TOKENS, TokenUse, TurnAsked, TurnTokens,
};
use huxflux_tasks::{block_task, close_task};
use serde_json::json;
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn an_idle_project_and_ordinary_progress_cost_nothing() {
    let mut team = Team::new(Some(1)).await;
    assert!(team.is_quiet().await);
    let id = team.planned("1").await;
    let (agent, start) = team.hire(1).await;
    assert!(team.is_quiet().await, "the leader did this itself");
    team.check(id, &start, "r1", false).await;
    let retry = team.start(agent).await;
    assert!(retry.message.text.contains("the output"), "a failed gate is for the worker");
    assert!(team.is_quiet().await);
}

#[tokio::test]
async fn what_happens_while_the_leader_works_comes_as_one_message() {
    let mut team = Team::new(Some(2)).await;
    say(&team.hub, User, team.leader, "Hi").await;
    let busy = team.start(team.leader).await;
    for title in ["1", "2"] {
        team.planned(title).await;
    }
    let (first, turn) = team.hire(1).await;
    let (_, second) = team.hire(2).await;
    let worker = caller(&team.hub, first).await;
    let block = move |tx: &mut huxflux_store::Tx<'_>| {
        let own = huxflux_tasks::task_of(tx.connection(), first)?.unwrap();
        block_task(tx, worker, own, "Which color?")
    };
    run(&team.hub, block).await.unwrap();
    team.end(&turn, Outcome::Finished).await;
    let failure = Failure { code: "x".into(), message: "Out of memory.".into() };
    team.end(&second, Outcome::Failed(failure)).await;
    team.plan(User, "3").await;
    assert!(team.is_quiet().await, "it still works");

    team.end(&busy, Outcome::Finished).await;
    let heard = team.hear(team.leader).await;
    let lines: Vec<_> = heard.lines().collect();
    assert_eq!(lines.len(), 6, "{heard}");
    assert!(heard.contains("- #1 \"1\" is blocked and needs you: Which color?"), "{heard}");
    assert!(heard.contains("#2 is not finished. Its last turn failed: Out of memory."), "{heard}");
    assert!(heard.contains("- The user added #3 \"3\"."), "{heard}");
    assert!(heard.ends_with("Ready to start: #3."), "{heard}");
    assert!(team.is_quiet().await, "it hears nothing twice, and its own turn wakes nobody");
}

#[tokio::test]
async fn an_answer_to_the_leader_wakes_it_but_not_an_answer_to_the_user() {
    let mut team = Team::new(Some(1)).await;
    let started = team.call("start_worker", json!({ "name": "scout", "message": "Look" })).await;
    let agent = started.trim_start_matches("Started ").trim_end_matches('.').parse().unwrap();
    team.prepare().await;
    assert_eq!(team.hear(agent).await, "Look");
    let heard = team.hear(team.leader).await;
    assert!(heard.starts_with(&format!("The worker \"scout\" ({agent}) has answered.")), "{heard}");
    say(&team.hub, User, agent, "Thanks").await;
    team.hear(agent).await;
    assert!(team.is_quiet().await);
}

#[tokio::test]
async fn a_message_that_does_not_arrive_is_not_sent_in_a_loop() {
    let mut team = Team::new(Some(1)).await;
    team.plan(User, "1").await;
    react(&team.hub).await;
    let (command, _) = team.runner.expect::<huxflux_protocol::StartTurn>(huxflux_protocol::START_TURN).await;
    team.runner.fail(command, "no_program").await;
    assert!(team.is_quiet().await);
    team.plan(User, "2").await;
    react(&team.hub).await;
    let heard = team.hear(team.leader).await;
    assert!(heard.contains("#1") && heard.contains("The user added #2"), "it comes with the next: {heard}");
}

#[tokio::test]
async fn a_message_that_the_user_takes_back_comes_with_the_next_news() {
    let mut team = Team::new(Some(1)).await;
    say(&team.hub, User, team.leader, "Hi").await;
    let busy = team.start(team.leader).await;
    team.plan(User, "1").await;
    react(&team.hub).await;
    team.end(&busy, Outcome::Finished).await;
    let leader = team.leader;
    for message in team.hub.read(move |connection| waiting_messages(connection, leader)).await {
        let cancel = move |tx: &mut huxflux_store::Tx<'_>| cancel_message(tx, User, message.id);
        run(&team.hub, cancel).await.ok();
    }
    let heard = team.hear(team.leader).await;
    assert!(heard.contains("The user added #1"), "{heard}");
}

#[tokio::test]
async fn the_leader_is_warned_once_before_the_tokens_are_used_up() {
    let mut team = Team::with(|new| huxflux_projects::NewProject { tokens: Some(100), ..new }).await;
    team.planned("1").await;
    let (_, start) = team.hire(1).await;
    for (new, heard) in [(70, false), (15, true), (5, false)] {
        team.runner
            .say(TURN_TOKENS, &TurnTokens { turn: start.turn, used: TokenUse::of(new + 7, Some(7)) })
            .await;
        react(&team.hub).await;
        if heard {
            let text = team.hear(team.leader).await;
            assert!(text.starts_with("The project has used 85 of its 100 tokens."), "{text}");
        }
        assert!(team.is_quiet().await, "{new}");
    }
    team.runner.say(TURN_TOKENS, &TurnTokens { turn: start.turn, used: TokenUse::of(17, Some(7)) }).await;
    react(&team.hub).await;
    assert_eq!(team.load().await.needs_attention, Some(Attention::TokensUsedUp));
}

#[tokio::test]
async fn after_missing_events_the_work_goes_on_and_nothing_happens_twice() {
    let mut team = Team::new(Some(1)).await;
    team.finished("1", "r1").await;
    team.merge(merged()).await;
    team.hear(team.leader).await;
    team.planned("2").await;
    team.hire(2).await;
    react(&team.hub).await;
    // As if the hub had been off for longer than events are kept.
    let forget = |tx: &mut huxflux_store::Tx<'_>| {
        tx.connection().execute("UPDATE projects_seen SET seq = 1", [])?;
        tx.connection().execute("DELETE FROM events WHERE seq < (SELECT max(seq) FROM events)", [])?;
        Ok(())
    };
    run(&team.hub, forget).await.unwrap();
    react(&team.hub).await;
    let heard = team.hear(team.leader).await;
    assert!(heard.starts_with("The hub was off and may have missed something."), "{heard}");
    assert!(team.is_quiet().await, "the finished task is not merged again");
}

#[tokio::test]
async fn the_leader_never_hears_what_it_did_itself() {
    let mut team = Team::new(Some(1)).await;
    let leader = caller(&team.hub, team.leader).await;
    let id = team.planned("1").await;
    run(&team.hub, move |tx| close_task(tx, leader, id)).await.unwrap();
    team.planned("2").await;
    assert!(team.is_quiet().await);
    team.plan(User, "3").await;
    react(&team.hub).await;
    assert_eq!(team.hear(team.leader).await, "The user added #3 \"3\".\n\nReady to start: #2, #3.");
}

#[tokio::test]
async fn a_worker_at_its_usage_limit_is_for_the_user_and_not_for_the_leader() {
    let mut team = Team::new(Some(1)).await;
    team.planned("1").await;
    let (_, start) = team.hire(1).await;
    let failure = Failure { code: USAGE_LIMIT.into(), message: "Used up.".into() };
    team.end(&start, Outcome::Failed(failure)).await;
    assert!(team.is_quiet().await);
}

#[tokio::test]
async fn a_finished_task_waits_while_others_work_and_nothing_can_start() {
    let mut team = Team::new(Some(2)).await;
    let (one, two) = (team.planned("1").await, team.planned("2").await);
    let first = team.hire(1).await.1;
    let second = team.hire(2).await.1;
    team.check(one, &first, "r1", true).await;
    team.merge(merged()).await;
    assert!(team.is_quiet().await, "it could only say that it waits");
    team.check(two, &second, "r2", true).await;
    team.merge(merged()).await;
    let heard = team.hear(team.leader).await;
    assert!(heard.contains("- #1 \"1\" is done") && heard.contains("- #2 \"2\" is done"), "{heard}");
    assert!(heard.ends_with("Nothing else is planned or running."), "{heard}");
    assert!(team.is_quiet().await);
}

#[tokio::test]
async fn a_finished_task_is_told_at_once_if_another_can_start() {
    let mut team = Team::new(Some(2)).await;
    let one = team.planned("1").await;
    for title in ["2", "3"] {
        team.planned(title).await;
    }
    let first = team.hire(1).await.1;
    team.hire(2).await;
    team.check(one, &first, "r1", true).await;
    team.merge(merged()).await;
    assert!(team.hear(team.leader).await.ends_with("Ready to start: #3."));
}

#[tokio::test]
async fn a_ready_task_is_no_reason_without_room_for_it() {
    let mut team = Team::new(Some(2)).await;
    let one = team.planned("1").await;
    for title in ["2", "3"] {
        team.planned(title).await;
    }
    let first = team.hire(1).await.1;
    let (_, second) = team.hire(2).await;
    let (id, one_worker) = (team.id, ProjectChange { workers: Some(1), ..ProjectChange::default() });
    run(&team.hub, move |tx| change_project(tx, User, id, &one_worker)).await.unwrap();
    team.check(one, &first, "r1", true).await;
    team.merge(merged()).await;
    assert!(team.is_quiet().await);
    let more = ProjectChange { workers: Some(2), ..ProjectChange::default() };
    run(&team.hub, move |tx| change_project(tx, User, id, &more)).await.unwrap();
    let heard = team.hear(team.leader).await;
    assert!(heard.contains("#1 \"1\" is done") && heard.ends_with("Ready to start: #3."), "{heard}");

    let failure = Failure { code: "x".into(), message: "Out of memory.".into() };
    team.end(&second, Outcome::Failed(failure)).await;
    assert!(team.hear(team.leader).await.contains("Out of memory."), "a problem never waits");
}

#[tokio::test]
async fn waiting_news_is_told_when_the_others_wait_for_the_user() {
    let mut team = Team::new(Some(2)).await;
    let one = team.planned("1").await;
    team.planned("2").await;
    let first = team.hire(1).await.1;
    let (_, second) = team.hire(2).await;
    let stop = CancellationToken::new();
    team.check(one, &first, "r1", true).await;
    team.merge(merged()).await;
    assert!(team.is_quiet().await);

    // No event that projects usually care about follows, so the running service has to notice it.
    let service = Box::new(ProjectsService { store: team.hub.store.clone() }).run(stop.clone());
    let running = tokio::spawn(service);
    let content = json!({ "kind": "form", "message": "Which color?" });
    let asked = TurnAsked { turn: second.turn, question: RequestId::generate(), content };
    team.runner.say(TURN_ASKED, &asked).await;
    let told = team.start(team.leader).await;
    assert!(told.message.text.contains("#1 \"1\" is done"), "{}", told.message.text);
    stop.cancel();
    running.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_leader_hears_of_its_project_at_once() {
    let team = Team::new(Some(1)).await;
    let leader = worker(&team.hub, team.machine, None).await;
    let stop = CancellationToken::new();
    let service = tokio::spawn(Box::new(ProjectsService { store: team.hub.store.clone() }).run(stop.clone()));
    // By then it has looked at everything once, and only waits for events.
    sleep(Duration::from_millis(50)).await;
    let new = new_project(ProjectLeader::Agent { agent: leader }, Some(1));
    run(&team.hub, move |tx| create_project(tx, User, new)).await.unwrap();
    let told = async {
        while team.hub.read(move |connection| waiting_messages(connection, leader)).await.is_empty() {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(Duration::from_secs(5), told).await.expect("nothing else has to happen first");
    stop.cancel();
    service.await.unwrap().unwrap();
}

/// The first task is merged, which can wait. The second one's gates are about to end.
async fn almost_done() -> (Team, CommandId, GatesDone) {
    let mut team = Team::new(Some(2)).await;
    let (first, second) = (team.planned("1").await, team.planned("2").await);
    let (_, one) = team.hire(1).await;
    let (_, two) = team.hire(2).await;
    team.check(first, &one, "r1", true).await;
    team.merge(merged()).await;
    let (command, done) = team.gates(second, &two, "r2", true).await;
    assert!(team.is_quiet().await, "the second one is still checked");
    (team, command, done)
}

async fn hears_of_both_after_the_last_merge(mut team: Team) {
    team.merge(merged()).await;
    let heard = team.hear(team.leader).await;
    assert!(heard.contains("- #1 \"1\" is done and its work is merged into"), "{heard}");
    assert!(heard.contains("- #2 \"2\" is done and its work is merged into"), "{heard}");
    assert!(heard.ends_with("Nothing else is planned or running."), "{heard}");
    assert!(team.is_quiet().await);
}

#[tokio::test]
async fn work_that_is_done_just_before_the_leader_is_told_is_merged_first() {
    let (mut team, command, done) = almost_done().await;
    team.end_gates_late(command, &done).await;
    hears_of_both_after_the_last_merge(team).await;
}

#[tokio::test]
async fn a_change_by_the_user_does_not_tell_the_leader_too_early() {
    let (mut team, command, done) = almost_done().await;
    team.runner.done(command, &done).await;
    let (id, tokens) = (team.id, Some(1000));
    let change = ProjectChange { tokens, ..ProjectChange::default() };
    run(&team.hub, move |tx| change_project(tx, User, id, &change)).await.unwrap();
    react(&team.hub).await;
    hears_of_both_after_the_last_merge(team).await;
}

#[tokio::test]
async fn a_project_is_unread_when_its_leader_is_and_not_for_its_workers() {
    let mut team = Team::new(Some(2)).await;
    let leader = team.leader;
    let read = move |tx: &mut huxflux_store::Tx<'_>| mark_read(tx, User, leader, u64::MAX);
    assert!(team.load().await.unread, "its first turn has ended");
    run(&team.hub, read).await.unwrap();
    assert!(!team.load().await.unread);

    team.planned("Paint").await;
    let (worker, start) = team.hire(1).await;
    team.end(&start, Outcome::Finished).await;
    let of_worker = team.hub.read(move |connection| reading(connection, worker)).await;
    assert!(of_worker.has_news && !of_worker.unread);
    assert!(!team.load().await.unread);
    assert!(!team.hub.read(projects).await[0].unread);

    run(&team.hub, move |tx| mark_unread(tx, User, leader)).await.unwrap();
    assert!(team.load().await.unread && team.hub.read(projects).await[0].unread);
}

#[tokio::test]
async fn a_worker_that_waits_for_a_secret_has_not_stopped() {
    let mut team = Team::new(Some(1)).await;
    let leader = caller(&team.hub, team.leader).await;
    team.plan(leader, "Deploy").await;
    let (_, start) = team.hire(1).await;
    let worker = caller(&team.hub, start.agent).await;
    let wanted = json!({ "what": "Token", "why": "To deploy", "hosts": ["a.dev"] });
    run(&team.hub, move |tx| huxflux_agents::tools().remove(0).call(tx, worker, wanted).map(drop))
        .await
        .unwrap();
    team.end(&start, Outcome::Finished).await;
    assert!(team.is_quiet().await, "only the user can help");
}
