use huxflux_policy::{Caller, Scope};
use huxflux_profiles::{profiles, remove_profile, set_access};
use huxflux_protocol::Network;

use crate::support::{content, hub, restricted, someone};

#[tokio::test]
async fn one_that_someone_has_stays() {
    let hub = hub();
    let id = hub.profile(content("Docs", &[], Network::Nothing)).await;
    hub.set(Scope::Default, restricted(Some(id))).await;
    let error = hub.write(move |tx| remove_profile(tx, Caller::User, id)).await.unwrap_err();
    assert_eq!(error.code(), "profile_in_use");

    hub.write(|tx| set_access(tx, Caller::User, Scope::Default, None)).await.unwrap();
    let by_agent = Caller::Agent(someone(None));
    assert_eq!(hub.write(move |tx| remove_profile(tx, by_agent, id)).await.unwrap_err().code(), "user_only");
    for _ in 0..2 {
        hub.write(move |tx| remove_profile(tx, Caller::User, id)).await.unwrap();
    }
    assert_eq!(hub.read(profiles).await.len(), 1);
}
