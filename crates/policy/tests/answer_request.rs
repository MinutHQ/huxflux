#![expect(clippy::unwrap_used, clippy::panic, reason = "a failed test should stop here")]

mod support;

use huxflux_kernel::RequestId;
use huxflux_policy::{Action, Answer, Caller, Decision, answer_request};
use support::{Hub, alone, hub};

async fn answer(hub: &Hub, caller: Caller, id: RequestId, answer: Answer) -> Result<bool, &'static str> {
    let result = hub.write(move |tx| answer_request(tx, caller, id, answer)).await;
    result.map(|request| request.is_some()).map_err(|error| error.code())
}

#[tokio::test]
async fn only_the_user_answers_and_only_once() {
    let (hub, me) = (hub(), alone());
    let Decision::WaitingForUser(id) = hub.attempt(me, Action::PushArtifact, "x").await else {
        panic!("should ask");
    };
    assert_eq!(answer(&hub, Caller::Agent(me), id, Answer::Approve).await, Err("user_only"));
    assert_eq!(
        answer(&hub, Caller::User, RequestId::generate(), Answer::Approve).await,
        Err("request_not_found")
    );

    assert_eq!(answer(&hub, Caller::User, id, Answer::Decline).await, Ok(true));
    assert_eq!(
        answer(&hub, Caller::User, id, Answer::Decline).await,
        Ok(false),
        "sending it twice is harmless"
    );
    assert_eq!(answer(&hub, Caller::User, id, Answer::Approve).await, Err("already_answered"));
    assert_eq!(hub.event_kinds().await, ["approval.requested", "approval.answered"]);

    assert_eq!(hub.attempt(me, Action::PushArtifact, "x").await, Decision::Declined);
}
