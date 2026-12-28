#![expect(clippy::unwrap_used, clippy::panic, reason = "a failed test should stop here")]

mod support;

use huxflux_kernel::GrantId;
use huxflux_policy::{Action, Caller, Decision, revoke_grant};
use support::{Hub, alone, hub, lasting, said_to};

async fn revoke(hub: &Hub, caller: Caller, id: GrantId) -> Result<(), &'static str> {
    hub.write(move |tx| revoke_grant(tx, caller, id)).await.map_err(|error| error.code())
}

#[tokio::test]
async fn the_user_and_the_agent_itself_can_take_it_back() {
    for by_user in [true, false] {
        let (hub, me) = (hub(), alone());
        let id = hub.grant(me, lasting(), said_to(me)).await.unwrap().id;
        assert_eq!(revoke(&hub, Caller::Agent(alone()), id).await, Err("grant_not_found"));

        let caller = if by_user { Caller::User } else { Caller::Agent(me) };
        assert_eq!(revoke(&hub, caller, id).await, Ok(()));
        assert_eq!(revoke(&hub, caller, id).await, Ok(()), "twice is harmless");
        assert_eq!(hub.event_kinds().await, ["grant.recorded", "grant.revoked"]);
        assert!(matches!(hub.attempt(me, Action::MergeMain, "x").await, Decision::WaitingForUser(_)));
    }
}
