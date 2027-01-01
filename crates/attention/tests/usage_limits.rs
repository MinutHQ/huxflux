use crate::support::{User, World, one};
use huxflux_agents::{LimitChoice, answer_limit, change_harness, stop_agent};
use huxflux_attention::Kind;
use huxflux_kernel::{Account, ProjectId};
use huxflux_machines::add_account;
use huxflux_protocol::{HARNESSES, KnownHarness, KnownHarnesses, Outcome};
use huxflux_tools::{Role, set_role};
use serde_json::json;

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
        accounts: false,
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

#[tokio::test]
async fn the_other_accounts_that_have_something_left_are_offered() {
    let mut world = World::new().await;
    let known = KnownHarness {
        name: "claude".into(),
        title: "Claude Code".into(),
        installed: true,
        install: None,
        sign_in: None,
        accounts: true,
    };
    world.runner.say(HARNESSES, &KnownHarnesses { harnesses: vec![known] }).await;
    let machine = world.machine;
    let mut add = Vec::new();
    for name in ["Work", "Spare"] {
        add.push(Account::Added(world.run(move |tx| add_account(tx, User, machine, "claude", name)).await));
    }
    let (ann, bob) = (world.worker("ann").await, world.worker("bob").await);
    let spare = add[1];
    world.run(move |tx| change_harness(tx, User, bob, ("claude", Some(spare)), [].into())).await;
    let limit = |resets_at_ms| Outcome::UsageLimit { message: "Used up".into(), resets_at_ms };
    for (agent, until) in [(ann, i64::MAX), (bob, i64::MAX)] {
        let turn = world.start(agent).await;
        world.end(turn, limit(Some(until))).await;
    }
    let needs = world.needs().await;
    let of = |agent| needs.iter().find(|need| need.agent == Some(agent)).unwrap();
    let text = "The usage limit of Claude Code with the account Main is reached. Wait until it resets, or use another account or coding agent.";
    assert_eq!(of(ann).text, text);
    let offered = |agent| -> Vec<_> {
        let switches = of(agent).answers.iter().filter(|one| one.label.starts_with("Continue with"));
        switches.map(|one| (one.label.clone(), one.address.clone(), one.body.clone().unwrap())).collect()
    };
    let work = json!({ "harness": "claude", "account": add[0] });
    assert_eq!(offered(ann), [("Continue with Work".into(), format!("/v1/agents/{ann}/harness"), work)]);
    assert_eq!(offered(bob).len(), 1, "both of the others, without the one that is used up");
}

#[tokio::test]
async fn an_account_is_offered_again_after_its_limit_has_reset() {
    let mut world = World::new().await;
    let known = KnownHarness {
        name: "claude".into(),
        title: "Claude Code".into(),
        installed: true,
        install: None,
        sign_in: None,
        accounts: true,
    };
    world.runner.say(HARNESSES, &KnownHarnesses { harnesses: vec![known] }).await;
    let machine = world.machine;
    let work = Account::Added(world.run(move |tx| add_account(tx, User, machine, "claude", "Work")).await);
    let (ann, bob) = (world.worker("ann").await, world.worker("bob").await);
    world.run(move |tx| change_harness(tx, User, bob, ("claude", Some(work)), [].into())).await;
    for (agent, until) in [(bob, 1), (ann, i64::MAX)] {
        let turn = world.start(agent).await;
        world.end(turn, Outcome::UsageLimit { message: "Used up".into(), resets_at_ms: Some(until) }).await;
    }
    let needs = world.needs().await;
    let need = needs.iter().find(|need| need.agent == Some(ann)).unwrap();
    assert!(need.answers.iter().any(|one| one.label == "Continue with Work"), "{need:?}");
}
