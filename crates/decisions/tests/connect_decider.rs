use huxflux_kernel::AgentId;
use huxflux_policy::{Caller, Subject};

use crate::support::{KEY, hub, played};

#[tokio::test]
async fn the_key_is_kept_but_never_shown() {
    let hub = hub();
    assert_eq!(hub.connect(Caller::User, played(None)).await, Err("key_missing"));
    hub.connect(Caller::User, played(Some(KEY))).await.unwrap();
    hub.connect(Caller::User, played(None)).await.unwrap();
    let connection = hub.connection().await.unwrap();
    assert!(connection.has_key);
    let shown = format!("{:?} {}", hub.events().await, serde_json::to_string(&connection).unwrap());
    assert!(shown.contains("decider.changed") && !shown.contains(KEY), "{shown}");
}

#[tokio::test]
async fn only_the_user_can_and_only_one_that_exists() {
    let hub = hub();
    let agent = Caller::Agent(Subject { agent: AgentId::generate(), project: None });
    assert_eq!(hub.connect(agent, played(Some(KEY))).await, Err("user_only"));
    let unknown = huxflux_decisions::NewConnection { decider: "other".into(), ..played(Some(KEY)) };
    assert_eq!(hub.connect(Caller::User, unknown).await, Err("unknown_decider"));
    assert_eq!(hub.connection().await, None);
}
