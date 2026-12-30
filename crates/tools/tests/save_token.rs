#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

mod support;

use huxflux_kernel::{AgentId, Token};
use huxflux_policy::Attempted;
use huxflux_tools::{Role, save_token};
use support::{call, hub, knock, token_for};

#[tokio::test]
async fn a_new_token_replaces_the_agents_earlier_one_and_no_other() {
    let (hub, tools) = (hub(), knock(&[Role::Worker]));
    let (one, other) = (AgentId::generate(), AgentId::generate());
    let (first, others) = (token_for(&hub, one).await, token_for(&hub, other).await);
    let second = token_for(&hub, one).await;
    assert_eq!(call(&hub, &tools, &first, "a").await, Err("unknown_agent"));
    assert!(matches!(call(&hub, &tools, &second, "a").await, Ok(Attempted::NotAllowed(_))));
    assert!(matches!(call(&hub, &tools, &others, "a").await, Ok(Attempted::NotAllowed(_))));
}

#[tokio::test]
async fn a_hash_that_is_not_one_or_belongs_to_another_agent_is_refused() {
    let hub = hub();
    let taken = token_for(&hub, AgentId::generate()).await;
    let new = Token::generate("agent").unwrap();
    for (hash, expected) in [
        (taken.hash(), Some("token_in_use")),
        (String::new(), Some("invalid_hash")),
        (new.reveal().to_owned(), Some("invalid_hash")),
        (new.hash(), None),
    ] {
        let saved = hub.write(move |tx| save_token(tx, AgentId::generate(), &hash)).await;
        assert_eq!(saved.err().map(|error| error.code()), expected);
    }
}
