use huxflux_policy::{Caller, Scope};
use huxflux_profiles::{
    ProfileContent, create_credential, create_profile, credential_header, limits_of, update_credential,
};
use huxflux_protocol::Network;

use crate::support::{content, credential, hub, restricted, someone};

#[tokio::test]
async fn an_agent_is_told_about_it_but_not_its_secret() {
    let hub = hub();
    let new = credential("Packages", Some("s3cret"));
    let id = hub.write(move |tx| create_credential(tx, Caller::User, new)).await.unwrap();
    let with = ProfileContent { credentials: vec![id], ..content("With", &[], Network::Nothing) };
    let profile = hub.profile(with).await;
    hub.set(Scope::Default, restricted(Some(profile))).await;
    let agent = someone(None);
    let limits = hub.read(move |connection| limits_of(connection, agent)).await;
    assert_eq!((limits.credentials[0].id, limits.credentials[0].version), (id, 1));
    assert!(!format!("{limits:?}").contains("s3cret"));

    // The hosts change, and the secret stays.
    let mut changed = credential("Packages", None);
    changed.content.hosts = vec!["b.dev".parse().unwrap()];
    hub.write(move |tx| update_credential(tx, Caller::User, id, changed)).await.unwrap();
    let limits = hub.read(move |connection| limits_of(connection, agent)).await;
    assert_eq!((limits.credentials[0].hosts[0].name(), limits.credentials[0].version), ("b.dev", 2));
    let value = || hub.read(move |connection| credential_header(connection, id));
    assert_eq!(value().await.value, "Bearer s3cret");
    let new = credential("Packages", Some("new"));
    hub.write(move |tx| update_credential(tx, Caller::User, id, new)).await.unwrap();
    assert_eq!(value().await.value, "Bearer new");
    let told = hub.event_kinds().await;
    let about = |kind: &str| told.iter().filter(|told| *told == kind).count();
    assert_eq!((about("credential.created"), about("credential.changed")), (1, 2));
}

#[tokio::test]
async fn only_the_user_adds_one_and_it_needs_a_secret() {
    let hub = hub();
    let agent = Caller::Agent(someone(None));
    for (caller, secret, code) in [(agent, Some("x"), "user_only"), (Caller::User, None, "invalid_secret")] {
        let new = credential("A", secret);
        let refused = hub.write(move |tx| create_credential(tx, caller, new)).await.unwrap_err();
        assert_eq!(refused.code(), code);
    }
    let new = || credential("A", Some("x"));
    let id = hub.write(move |tx| create_credential(tx, Caller::User, new())).await.unwrap();
    let again = hub.write(move |tx| create_credential(tx, Caller::User, new())).await.unwrap_err();
    assert_eq!(again.code(), "name_taken");
    let changed = hub.write(move |tx| update_credential(tx, agent, id, new())).await.unwrap_err();
    assert_eq!(changed.code(), "user_only");

    let missing = huxflux_kernel::CredentialId::generate();
    let with = ProfileContent { credentials: vec![missing], ..content("With", &[], Network::Nothing) };
    let refused = hub.write(move |tx| create_profile(tx, Caller::User, with)).await.unwrap_err();
    assert_eq!(refused.code(), "credential_not_found");
}
