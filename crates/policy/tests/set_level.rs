#![expect(clippy::unwrap_used, clippy::panic, reason = "a failed test should stop here")]

mod support;

use huxflux_policy::{Action, Caller, Decision, Level, Scope, set_level};
use support::{alone, hub, in_project, lasting, said_to};

#[tokio::test]
async fn an_agent_can_only_reduce_its_own_permissions() {
    let (hub, me) = (hub(), in_project());
    let (agent, action) = (Caller::Agent(me), Action::StartWorker);
    let own = Scope::Agent(me.agent);
    for scope in [Scope::Default, Scope::Project(me.project.unwrap()), Scope::Agent(alone().agent)] {
        let error = hub.set(agent, scope, action, Level::Never).await.unwrap_err();
        assert_eq!(error.code(), "only_stricter");
    }
    hub.set(agent, own, action, Level::Ask).await.unwrap();
    assert_eq!(hub.set(agent, own, action, Level::IfTold).await.unwrap_err().code(), "only_stricter");
    let cleared = hub.write(move |tx| set_level(tx, agent, own, action, None)).await;
    assert_eq!(cleared.unwrap_err().code(), "only_stricter");
    assert!(matches!(hub.attempt(me, action, "x").await, Decision::WaitingForUser(_)));

    hub.write(move |tx| set_level(tx, Caller::User, own, action, None)).await.unwrap();
    assert_eq!(hub.attempt(me, action, "x").await, Decision::Allowed);
}

#[tokio::test]
async fn a_grant_ends_with_the_level_and_does_not_return() {
    for level in [Level::Never, Level::Ask, Level::Always] {
        let (hub, me) = (hub(), alone());
        hub.grant(me, lasting(), said_to(me)).await.unwrap();
        hub.set(Caller::User, Scope::Default, Action::MergeMain, level).await.unwrap();
        hub.set(Caller::User, Scope::Default, Action::MergeMain, Level::IfTold).await.unwrap();
        assert!(matches!(hub.attempt(me, Action::MergeMain, "x").await, Decision::WaitingForUser(_)));
    }
}

#[tokio::test]
async fn changing_the_default_leaves_a_project_with_its_own_level_alone() {
    let (hub, me) = (hub(), in_project());
    let project = Scope::Project(me.project.unwrap());
    hub.set(Caller::User, project, Action::MergeMain, Level::IfTold).await.unwrap();
    hub.grant(me, lasting(), said_to(me)).await.unwrap();
    hub.set(Caller::User, Scope::Default, Action::MergeMain, Level::Never).await.unwrap();
    assert_eq!(hub.attempt(me, Action::MergeMain, "x").await, Decision::Allowed);
}

#[tokio::test]
async fn setting_the_same_level_again_is_not_a_change() {
    let hub = hub();
    for _ in 0..2 {
        hub.set(Caller::User, Scope::Default, Action::MergeMain, Level::Ask).await.unwrap();
    }
    assert_eq!(hub.event_kinds().await, ["policy.changed"]);
}
