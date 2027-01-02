use crate::support::{call, hub, knock, token_for};
use huxflux_kernel::AgentId;
use huxflux_policy::Attempted;
use huxflux_tools::{Role, forget_token};

#[tokio::test]
async fn an_agent_without_its_token_can_call_nothing_and_others_still_can() {
    let (hub, tools) = (hub(), knock(&[Role::Worker]));
    let (one, other) = (AgentId::generate(), AgentId::generate());
    let (gone, kept) = (token_for(&hub, one).await, token_for(&hub, other).await);
    hub.write(move |tx| forget_token(tx, one)).await.unwrap();
    assert_eq!(call(&hub, &tools, &gone, "a").await, Err("unknown_agent"));
    assert!(matches!(call(&hub, &tools, &kept, "a").await, Ok(Attempted::NotAllowed(_))));
}
