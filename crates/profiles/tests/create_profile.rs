use huxflux_policy::Caller;
use huxflux_profiles::{create_profile, profiles};
use huxflux_protocol::Network;

use crate::support::{content, hub, someone};

#[tokio::test]
async fn a_profile_is_listed_after_the_built_in_one() {
    let hub = hub();
    let id = hub.profile(content("Docs", &["~/docs"], Network::Nothing)).await;
    let all = hub.read(profiles).await;
    assert_eq!(all.iter().map(|profile| profile.id).collect::<Vec<_>>(), [None, Some(id)]);
    assert!(all[1].meaning.iter().any(|line| line.contains("read ~/docs")), "{:?}", all[1].meaning);
    assert_eq!(hub.event_kinds().await, ["profile.created"]);
}

#[tokio::test]
async fn a_name_is_used_once() {
    let hub = hub();
    hub.profile(content("Docs", &[], Network::Nothing)).await;
    for name in ["Docs", " Docs ", "Standard"] {
        let new = content(name, &[], Network::Nothing);
        let error = hub.write(move |tx| create_profile(tx, Caller::User, new)).await.unwrap_err();
        assert_eq!(error.code(), "name_taken", "{name}");
    }
}

#[tokio::test]
async fn an_agent_can_not_make_one() {
    let caller = Caller::Agent(someone(None));
    let new = content("Mine", &[], Network::Everything);
    let error = hub().write(move |tx| create_profile(tx, caller, new)).await.unwrap_err();
    assert_eq!(error.code(), "user_only");
}
