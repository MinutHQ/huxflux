use crate::support::{alone, hub, in_project, once, said_to};
use huxflux_kernel::{ConnectionId, Error};
use huxflux_policy::{Action, Answer, Attempt, Caller, Decision, Level, Scope, answer_request, authorize};

#[tokio::test]
async fn the_user_needs_no_permission() {
    let attempt = Attempt {
        action: Action::ExceedBudget,
        target: String::new(),
        summary: String::new(),
        passed_gates: vec![],
    };
    let decision = hub().write(|tx| authorize(tx, Caller::User, attempt)).await.unwrap();
    assert_eq!(decision, Decision::Allowed);
}

#[tokio::test]
async fn an_approval_covers_one_target_once() {
    let (hub, me) = (hub(), alone());
    let Decision::WaitingForUser(id) = hub.attempt(me, Action::MergeMain, "pull 1 at abc").await else {
        panic!("should ask");
    };
    assert_eq!(hub.attempt(me, Action::MergeMain, "pull 1 at abc").await, Decision::WaitingForUser(id));

    hub.write(move |tx| answer_request(tx, Caller::User, id, Answer::Approve)).await.unwrap();
    let moved = hub.attempt(me, Action::MergeMain, "pull 1 at def").await;
    assert!(
        matches!(moved, Decision::WaitingForUser(other) if other != id),
        "a new commit needs a new answer"
    );
    let other_agent = hub.attempt(alone(), Action::MergeMain, "pull 1 at abc").await;
    assert!(matches!(other_agent, Decision::WaitingForUser(_)));

    assert_eq!(hub.attempt(me, Action::MergeMain, "pull 1 at abc").await, Decision::Allowed);
    let again = hub.attempt(me, Action::MergeMain, "pull 1 at abc").await;
    assert!(matches!(again, Decision::WaitingForUser(other) if other != id));
}

#[tokio::test]
async fn an_approval_is_not_used_up_when_the_action_fails() {
    let (hub, me) = (hub(), alone());
    let Decision::WaitingForUser(id) = hub.attempt(me, Action::MergeMain, "x").await else {
        panic!("should ask");
    };
    hub.write(move |tx| answer_request(tx, Caller::User, id, Answer::Approve)).await.unwrap();
    let attempt = || Attempt {
        action: Action::MergeMain,
        target: "x".into(),
        summary: String::new(),
        passed_gates: vec![],
    };

    let failed = attempt();
    let result = hub.write(move |tx| {
        assert_eq!(authorize(tx, Caller::Agent(me), failed)?, Decision::Allowed);
        Err::<(), _>(Error::conflict("merge_failed", ""))
    });
    assert_eq!(result.await.unwrap_err().code(), "merge_failed");

    assert_eq!(hub.attempt(me, Action::MergeMain, "x").await, Decision::Allowed);
}

#[tokio::test]
async fn a_question_disappears_when_it_no_longer_matters() {
    let (hub, me) = (hub(), alone());
    let asked = hub.attempt(me, Action::MergeMain, "x").await;
    assert!(matches!(asked, Decision::WaitingForUser(_)));
    hub.set(Caller::User, Scope::Default, Action::MergeMain, Level::Always).await.unwrap();
    assert_eq!(hub.attempt(me, Action::MergeMain, "x").await, Decision::Allowed);
    assert_eq!(hub.store.read(huxflux_policy::waiting_requests).await.unwrap(), []);
    assert_eq!(hub.event_kinds().await, ["approval.requested", "policy.changed", "approval.closed"]);
}

#[tokio::test]
async fn a_single_use_grant_works_once() {
    let (hub, me) = (hub(), in_project());
    hub.grant(me, once(), said_to(me)).await.unwrap();
    assert_eq!(hub.attempt(me, Action::MergeMain, "x").await, Decision::Allowed);
    assert!(matches!(hub.attempt(me, Action::MergeMain, "y").await, Decision::WaitingForUser(_)));
}

#[tokio::test]
async fn an_outside_agent_only_starts_work() {
    let (hub, me) = (hub(), Caller::Outside(ConnectionId::generate()));
    for action in Action::ALL.iter().copied() {
        let attempt = Attempt { action, target: "x".into(), summary: String::new(), passed_gates: vec![] };
        let decision = hub.write(move |tx| authorize(tx, me, attempt)).await.unwrap();
        let may = matches!(action, Action::StartWorker | Action::StartProject);
        assert_eq!(decision, if may { Decision::Allowed } else { Decision::Denied }, "{action:?}");
    }
    let Decision::WaitingForUser(id) = hub.attempt(alone(), Action::MergeMain, "x").await else {
        panic!("should ask");
    };
    let answered = hub.write(move |tx| answer_request(tx, me, id, Answer::Approve)).await;
    assert_eq!(answered.unwrap_err().code(), "user_only");
}
