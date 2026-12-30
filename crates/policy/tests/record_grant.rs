#![expect(clippy::unwrap_used, clippy::panic, reason = "a failed test should stop here")]

mod support;

use huxflux_policy::{
    Action, Author, Caller, Decision, Evidence, Level, Scope, Terms, active_grants, revoke_grant,
};
use support::{alone, hub, in_project, lasting, once, said_earlier, said_to};

#[tokio::test]
async fn the_users_words_allow_it_when_the_gates_pass() {
    let (hub, me) = (hub(), in_project());
    let terms = Terms { gates: vec!["tests".into()], ..lasting() };
    hub.grant(me, terms, said_to(me)).await.unwrap();
    let waiting = Decision::WaitingForGates(vec!["tests".into()]);
    assert_eq!(hub.attempt(me, Action::MergeMain, "x").await, waiting);
    assert_eq!(hub.attempt_with(me, Action::MergeMain, "x", &["tests"]).await, Decision::Allowed);
    assert_eq!(hub.attempt_with(me, Action::MergeMain, "y", &["tests"]).await, Decision::Allowed);
}

#[tokio::test]
async fn nobody_elses_words_do() {
    let (hub, me) = (hub(), alone());
    for author in [Author::Agent, Author::OutsideAgent, Author::Artifact, Author::Event] {
        let error = hub.grant(me, lasting(), Evidence { author, ..said_to(me) }).await.unwrap_err();
        assert_eq!(error.code(), "not_from_user");
    }
    assert_eq!(hub.events().await, []);
}

#[tokio::test]
async fn it_does_not_reach_another_agent_or_project() {
    let (hub, me) = (hub(), in_project());
    hub.grant(me, lasting(), said_to(me)).await.unwrap();
    let worker = huxflux_policy::Subject { project: me.project, ..alone() };
    let moved = huxflux_policy::Subject { project: None, ..me };
    for other in [worker, moved] {
        assert!(matches!(hub.attempt(other, Action::MergeMain, "x").await, Decision::WaitingForUser(_)));
    }
}

#[tokio::test]
async fn sending_it_twice_gives_one_grant() {
    let (hub, me) = (hub(), alone());
    let evidence = said_to(me);
    let first = hub.grant(me, lasting(), evidence).await.unwrap();
    assert_eq!(hub.grant(me, lasting(), evidence).await.unwrap(), first);
    assert_eq!(hub.grant(me, once(), evidence).await.unwrap_err().code(), "message_already_used");
    let now = jiff::Timestamp::now();
    let active =
        hub.store.read(move |connection| active_grants(connection, Some(me.agent), now)).await.unwrap();
    assert_eq!(active, [first]);
}

#[tokio::test]
async fn an_undone_grant_does_not_come_back_from_an_old_message() {
    let (hub, me) = (hub(), alone());
    let (older, used) = (said_earlier(me), said_earlier(me));
    let grant = hub.grant(me, lasting(), used).await.unwrap();
    hub.write(move |tx| revoke_grant(tx, Caller::User, grant.id)).await.unwrap();

    assert_eq!(hub.grant(me, lasting(), used).await.unwrap_err().code(), "message_already_used");
    assert_eq!(hub.grant(me, lasting(), older).await.unwrap_err().code(), "permission_taken_back");
    hub.grant(me, lasting(), said_to(me)).await.expect("the user can say it again");
}

#[tokio::test]
async fn using_one_up_does_not_block_another_the_user_already_gave() {
    let (hub, me) = (hub(), alone());
    let (first, second) = (said_earlier(me), said_earlier(me));
    hub.grant(me, once(), first).await.unwrap();
    assert_eq!(hub.attempt(me, Action::MergeMain, "x").await, Decision::Allowed);
    hub.grant(me, once(), second).await.unwrap();
    assert_eq!(hub.attempt(me, Action::MergeMain, "y").await, Decision::Allowed);
}

#[tokio::test]
async fn the_policy_sets_the_limit() {
    let (hub, me) = (hub(), alone());
    hub.set(Caller::User, Scope::Default, Action::MergeMain, Level::Ask).await.unwrap();
    assert_eq!(hub.grant(me, lasting(), said_to(me)).await.unwrap_err().code(), "grant_not_allowed");
}
