use crate::support::{as_agent, end, hub, say, start, working_agent};
use huxflux_agents::{dismiss_failure, last_turns};
use huxflux_kernel::{Result, TurnId};
use huxflux_policy::Caller::{self, User};
use huxflux_protocol::{Failure, Outcome};
use huxflux_testkit::Hub;

fn failed() -> Outcome {
    Outcome::Failed(Failure { code: "x".into(), message: "Out of memory".into() })
}

async fn dismiss(hub: &Hub, caller: Caller, turn: TurnId) -> Result<(), &'static str> {
    hub.write(move |tx| dismiss_failure(tx, caller, turn)).await.map_err(|error| error.code())
}

async fn is_dismissed(hub: &Hub) -> bool {
    hub.read(last_turns).await.remove(0).dismissed
}

#[tokio::test]
async fn a_dismissed_failure_stays_so_and_the_next_one_is_new() {
    let hub = hub();
    let (agent, mut runner, first) = working_agent(&hub).await;
    assert_eq!(dismiss(&hub, User, first).await, Err("not_a_failure"), "it still runs");
    end(&mut runner, first, failed()).await;
    assert_eq!(dismiss(&hub, as_agent(agent), first).await, Err("user_only"));
    assert!(!is_dismissed(&hub).await);
    let (phone, laptop) = tokio::join!(dismiss(&hub, User, first), dismiss(&hub, User, first));
    assert_eq!((phone, laptop), (Ok(()), Ok(())));
    assert!(is_dismissed(&hub).await);
    let events = hub.events_about(&format!("agent:{agent}")).await;
    assert_eq!(events.iter().filter(|kind| *kind == "agent.failure_dismissed").count(), 1);

    say(&hub, agent, "again").await;
    let second = start(&mut runner, "again").await;
    end(&mut runner, second, failed()).await;
    // A device that hasn't heard of the second failure can only mean the first.
    assert_eq!(dismiss(&hub, User, first).await, Ok(()));
    assert!(!is_dismissed(&hub).await);
}

#[tokio::test]
async fn only_a_failure_can_be_dismissed() {
    let limit = Outcome::UsageLimit { message: "Used up".into(), resets_at_ms: None };
    for outcome in [Outcome::Finished, Outcome::Stopped, limit] {
        let hub = hub();
        let (_, mut runner, turn) = working_agent(&hub).await;
        end(&mut runner, turn, outcome).await;
        assert_eq!(dismiss(&hub, User, turn).await, Err("not_a_failure"));
    }
    assert_eq!(dismiss(&hub(), User, TurnId::generate()).await, Err("turn_not_found"));
}
