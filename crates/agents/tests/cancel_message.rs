#![expect(clippy::unwrap_used, clippy::panic, reason = "a failed test should stop here")]

mod support;

use huxflux_agents::cancel_message;
use huxflux_policy::Caller;
use huxflux_protocol::Outcome;
use support::{as_agent, end, hub, message_state, say, start, working_agent};

#[tokio::test]
async fn only_a_message_in_the_queue_can_be_taken_back() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    let (a, b) = (say(&hub, agent, "a").await, say(&hub, agent, "b").await);
    let not_theirs = hub.write(move |tx| cancel_message(tx, as_agent(agent), a)).await;
    assert_eq!(not_theirs.unwrap_err().code(), "message_not_found");
    for _ in 0..2 {
        hub.write(move |tx| cancel_message(tx, Caller::User, a)).await.unwrap();
    }
    assert_eq!(message_state(&hub, a).await, "cancelled");

    end(&mut runner, turn, Outcome::Finished).await;
    let on_its_way = hub.write(move |tx| cancel_message(tx, Caller::User, b)).await;
    assert_eq!(on_its_way.unwrap_err().code(), "already_sent");
    start(&mut runner, "b").await;
}
