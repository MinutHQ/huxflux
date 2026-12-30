use huxflux_policy::Caller;
use huxflux_profiles::{ProfileContent, create_credential, remove_credential, remove_profile};
use huxflux_protocol::Network;

use crate::support::{content, credential, hub, someone};

#[tokio::test]
async fn one_that_a_profile_has_stays() {
    let hub = hub();
    let new = credential("A", Some("x"));
    let id = hub.write(move |tx| create_credential(tx, Caller::User, new)).await.unwrap();
    let with = ProfileContent { credentials: vec![id], ..content("With", &[], Network::Nothing) };
    let profile = hub.profile(with).await;
    let refused = hub.write(move |tx| remove_credential(tx, Caller::User, id)).await.unwrap_err();
    assert_eq!((refused.code(), refused.message().contains("\"With\"")), ("credential_in_use", true));

    hub.write(move |tx| remove_profile(tx, Caller::User, profile)).await.unwrap();
    let by_agent = Caller::Agent(someone(None));
    let refused = hub.write(move |tx| remove_credential(tx, by_agent, id)).await.unwrap_err();
    assert_eq!(refused.code(), "user_only");
    for _ in 0..2 {
        hub.write(move |tx| remove_credential(tx, Caller::User, id)).await.unwrap();
    }
    assert!(hub.event_kinds().await.contains(&"credential.removed".to_owned()));
}
