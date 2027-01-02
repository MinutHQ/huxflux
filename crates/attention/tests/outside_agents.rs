use std::collections::{BTreeMap, BTreeSet};

use crate::support::{User, World, said};
use huxflux_access::{Rights, add_connection};
use huxflux_agents::{NewAgent, create_agent};
use huxflux_attention::Kind;
use huxflux_policy::{Attempted, Caller};
use huxflux_profiles::Access;
use huxflux_protocol::{Outcome, TURN_TOKENS, TokenUse, TurnTokens};

#[tokio::test]
async fn the_work_of_an_outside_agent_says_whose_it_is() {
    let mut world = World::new().await;
    let rights = Rights {
        repositories: BTreeSet::new(),
        machines: BTreeSet::from([world.machine]),
        harnesses: BTreeSet::from(["claude".into()]),
        access: Access::default(),
        workers: 1,
        tokens: 10,
        projects: false,
        answers_permissions: false,
        callbacks: BTreeSet::new(),
    };
    let (id, _) = world.run(move |tx| add_connection(tx, User, "planner", None, rights)).await;
    let machine = world.machine;
    let new = NewAgent {
        account: None,
        name: Some("helper".into()),
        message: Some(said("go")),
        harness: "claude".into(),
        machine,
        repository: None,
        base: None,
        direct: false,
        project: None,
        access: None,
        settings: BTreeMap::new(),
    };
    let made = world.run(move |tx| create_agent(tx, Caller::Outside(id), new)).await;
    assert!(matches!(made, Attempted::Done(_)));
    world.prepare().await;
    let turn = world.started().await;
    world.ask(turn, "Which one?").await;
    let need = world.needs().await.remove(0);
    assert_eq!((need.title.as_str(), need.asked_by.as_deref()), ("helper", Some("planner")));

    world.runner.say(TURN_TOKENS, &TurnTokens { turn, used: TokenUse::of(10, Some(0)) }).await;
    world.end(turn, Outcome::Finished).await;
    let need = world.needs().await.remove(0);
    assert_eq!((need.kind, need.title.as_str()), (Kind::TokensUsedUp, "planner"));
    assert_eq!(need.answer_at, Some(format!("/v1/connections/{id}")));
}
