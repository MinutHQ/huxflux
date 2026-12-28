#![expect(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "a failed test should stop here")]

mod support;

use huxflux_kernel::AgentId;
use huxflux_machines::create_pairing_code;
use huxflux_policy::{Caller, Subject};
use support::hub;

#[tokio::test]
async fn only_the_user_can_and_the_code_is_not_saved() {
    let hub = hub();
    let agent = Caller::Agent(Subject { agent: AgentId::generate(), project: None });
    let refused = hub.write(move |tx| create_pairing_code(tx, agent)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");

    let code = hub.write(|tx| create_pairing_code(tx, Caller::User)).await.unwrap().code;
    let saved: Vec<String> = hub.rows("SELECT code_hash FROM machines_pairing_codes").await;
    assert_eq!(saved.len(), 1);
    assert!(!saved.contains(&code));
}
