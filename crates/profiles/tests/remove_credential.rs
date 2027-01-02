use huxflux_policy::Caller;
use huxflux_profiles::{ProfileContent, create_credential, credential_uses, profiles, remove_credential};
use huxflux_protocol::Network;

use crate::support::{content, credential, hub, someone};

#[tokio::test]
async fn it_goes_away_also_where_it_is_used() {
    let hub = hub();
    let new = credential("A", Some("x"));
    let id = hub.write(move |tx| create_credential(tx, Caller::User, new)).await.unwrap();
    let with = ProfileContent { credentials: vec![id], ..content("With", &[], Network::Nothing) };
    let profile = hub.profile(with).await;
    assert_eq!(hub.read(credential_uses).await[0].profiles, [profile]);

    let by_agent = Caller::Agent(someone(None));
    let refused = hub.write(move |tx| remove_credential(tx, by_agent, id)).await.unwrap_err();
    assert_eq!(refused.code(), "user_only");
    for expected in [true, false] {
        assert_eq!(hub.write(move |tx| remove_credential(tx, Caller::User, id)).await.unwrap(), expected);
    }
    let left = hub.read(profiles).await;
    let left = left.iter().find(|one| one.id == Some(profile)).unwrap();
    assert!(left.content.credentials.is_empty(), "{left:?}");
    let kinds = hub.event_kinds().await;
    assert!(kinds.ends_with(&["profile.changed".to_owned(), "credential.removed".to_owned()]), "{kinds:?}");
}
