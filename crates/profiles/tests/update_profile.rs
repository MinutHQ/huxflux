use huxflux_policy::{Caller, Scope};
use huxflux_profiles::{limits_of, update_profile};
use huxflux_protocol::Network;

use crate::support::{content, hub, restricted, someone};

#[tokio::test]
async fn a_change_applies_to_everyone_who_has_it() {
    let (hub, agent) = (hub(), someone(None));
    let id = hub.profile(content("Docs", &["~/docs"], Network::Nothing)).await;
    hub.set(Scope::Agent(agent.agent), restricted(Some(id))).await;
    for _ in 0..2 {
        let new = content("Docs", &["~/notes"], Network::Everything);
        hub.write(move |tx| update_profile(tx, Caller::User, id, new)).await.unwrap();
    }
    let limits = hub.read(move |connection| limits_of(connection, agent)).await;
    assert_eq!((limits.read, limits.network), (vec!["~/notes".to_owned()], Network::Everything));
    assert_eq!(hub.event_kinds().await, ["profile.created", "access.changed", "profile.changed"]);
}

#[tokio::test]
async fn an_agent_can_not_change_its_own() {
    let (hub, agent) = (hub(), someone(None));
    let id = hub.profile(content("Docs", &[], Network::Nothing)).await;
    let new = content("Docs", &[], Network::Everything);
    let error = hub.write(move |tx| update_profile(tx, Caller::Agent(agent), id, new)).await.unwrap_err();
    assert_eq!(error.code(), "user_only");
}
