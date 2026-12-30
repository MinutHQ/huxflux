use crate::support::{Team, User, caller, merged, react, run, say};
use huxflux_agents::{USAGE_LIMIT, cancel_message, waiting_messages};
use huxflux_projects::Attention;
use huxflux_protocol::{Failure, Outcome, TURN_TOKENS, TurnTokens};
use huxflux_tasks::{block_task, close_task};
use serde_json::json;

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
        team.runner.say(TURN_TOKENS, &TurnTokens { turn: start.turn, new, cached: 7 }).await;
        react(&team.hub).await;
        if heard {
            let text = team.hear(team.leader).await;
            assert!(text.starts_with("The project has used 85 of its 100 tokens."), "{text}");
        }
        assert!(team.is_quiet().await, "{new}");
    }
    team.runner.say(TURN_TOKENS, &TurnTokens { turn: start.turn, new: 10, cached: 7 }).await;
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
