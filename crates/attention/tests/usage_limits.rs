use crate::support::{User, World, one};
use huxflux_agents::{LimitChoice, answer_limit, stop_agent};
use huxflux_attention::Kind;
use huxflux_kernel::ProjectId;
use huxflux_protocol::{HARNESSES, KnownHarness, KnownHarnesses, Outcome};
use huxflux_tools::{Role, set_role};

#[tokio::test]
async fn a_usage_limit_waits_until_the_user_has_chosen() {
    let mut world = World::new().await;
    let (project, ann) = (ProjectId::generate(), world.worker("ann").await);
    // Also for the worker of a leader, because it is the user's plan.
    world.run(move |tx| set_role(tx, ann, Role::Worker, Some(project))).await;
    let choose = |choice| move |tx: &mut huxflux_store::Tx<'_>| answer_limit(tx, User, ann, choice);
    let turn = world.start(ann).await;
    let limit = |resets_at_ms| Outcome::UsageLimit { message: "Used up".into(), resets_at_ms };
    world.end(turn, limit(Some(i64::MAX))).await;
    let text = "The usage limit of claude is reached. Wait until it resets, or use another coding agent.";
    assert_eq!(world.listed().await, one(Kind::UsageLimit, "ann", text));
    assert_eq!(world.needs().await[0].answer_at, Some(format!("/v1/agents/{ann}/usage-limit")));
    world.run(choose(LimitChoice::Wait)).await;
    assert_eq!(world.needs().await, [], "it goes on by itself");
    world.run(choose(LimitChoice::TryNow)).await;
    let turn = world.started().await;
    world.end(turn, limit(None)).await;
    assert!(world.needs().await[0].text.contains("It isn't known when it resets."));
    world.run(move |tx| set_role(tx, ann, Role::Worker, None)).await;
    world.run(move |tx| stop_agent(tx, User, ann)).await;
    assert_eq!(world.needs().await, [], "the user gave it up");
}

#[tokio::test]
async fn a_usage_limit_names_the_coding_agent_as_people_know_it() {
    let mut world = World::new().await;
    let ann = world.worker("ann").await;
    let turn = world.start(ann).await;
    let known = |installed| KnownHarness {
        name: "claude".into(),
        title: "Claude Code".into(),
        installed,
        install: None,
        sign_in: None,
    };
    world.runner.say(HARNESSES, &KnownHarnesses { harnesses: vec![known(true)] }).await;
    world.end(turn, Outcome::UsageLimit { message: "Used up".into(), resets_at_ms: None }).await;
    let text = world.needs().await.remove(0).text;
    assert!(text.starts_with("The usage limit of Claude Code is reached."), "{text}");

    world.runner.say(HARNESSES, &KnownHarnesses { harnesses: vec![known(false)] }).await;
    assert!(world.needs().await[0].text.contains("Claude Code"), "it was removed from the machine");
    world.runner.say(HARNESSES, &KnownHarnesses { harnesses: Vec::new() }).await;
    let text = world.needs().await.remove(0).text;
    assert!(text.starts_with("The usage limit of claude is reached."), "nobody knows it any more: {text}");
}
