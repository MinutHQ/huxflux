use huxflux_agents::delete_credential;
use huxflux_kernel::CredentialId;
use huxflux_policy::Caller;
use huxflux_profiles::{CredentialContent, NewCredential, SentAs, create_credential};
use huxflux_protocol::{FORGET_CREDENTIAL, ForgetCredential};

use crate::support::{hub, ready_agent};

#[tokio::test]
async fn machines_hear_at_once_that_it_is_gone() {
    let hub = hub();
    let (_, mut runner) = ready_agent(&hub).await;
    let hosts = vec!["a.example.com".parse().unwrap()];
    let content =
        CredentialContent { name: "A".into(), hosts, sent_as: SentAs::Bearer, variables: Vec::new() };
    let new = NewCredential { content, secret: Some("x".into()) };
    let id: CredentialId = hub.write(move |tx| create_credential(tx, Caller::User, new)).await.unwrap();
    hub.write(move |tx| delete_credential(tx, Caller::User, id)).await.unwrap();
    let (command, forget) = runner.expect::<ForgetCredential>(FORGET_CREDENTIAL).await;
    assert_eq!(forget.id, id);
    runner.done(command, &()).await;
    hub.write(move |tx| delete_credential(tx, Caller::User, id)).await.unwrap();
    assert_eq!(runner.pending().await, [], "there is nothing left to forget");
}
