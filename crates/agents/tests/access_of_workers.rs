//! What a leader can give, on the machines where both work.

use std::sync::Arc;

use huxflux_agents::create_agent;
use huxflux_kernel::{MachineId, ProfileId};
use huxflux_policy::{Attempted, Caller, Scope, Subject};
use huxflux_profiles::{
    Access, CredentialContent, GivenTo, NewCredential, ProfileContent, SentAs, create_credential,
    create_profile, give_credential, set_access,
};
use huxflux_protocol::{AccessLevel, Browser, Network, RunsIn};
use huxflux_sandboxes::{Abilities, Kinds, NewSandbox, create_sandbox, sandboxes};
use huxflux_testkit::Hub;
use huxflux_tools::{Role, set_role};

use crate::{
    access::NoKind,
    support::{create, hub, new_agent},
};

const fn access(runs_in: RunsIn, level: AccessLevel, profile: Option<ProfileId>) -> Access {
    Access { runs_in, level, profile, browser: Browser::None }
}

const ALL: Access = access(RunsIn::Machine, AccessLevel::Full, None);
const ALL_OF_SANDBOX: Access = access(RunsIn::LocalSandbox, AccessLevel::Full, None);

async fn sandbox(hub: &Hub, name: &str, level: AccessLevel, profile: Option<ProfileId>) -> MachineId {
    let kinds = Kinds::new(vec![Arc::new(NoKind(Abilities::local()))]);
    let new = NewSandbox {
        name: name.into(),
        kind: "none".into(),
        image: "image".into(),
        level,
        profile,
        minutes: None,
        pause_minutes: None,
    };
    hub.write(move |tx| create_sandbox(tx, Caller::User, &kinds, new)).await.unwrap();
    let name = name.to_owned();
    hub.read(sandboxes).await.into_iter().find(|one| one.name == name).unwrap().machine
}

/// Starts a worker on `to`, for a leader on `from` with this access. Without `wanted`, as leaders' tools do it.
async fn start(
    hub: &Hub,
    (from, has): (MachineId, Access),
    (to, wanted): (MachineId, Option<Access>),
) -> Result<(), String> {
    let leader = create(hub, Caller::User, from).await;
    let prepare = move |tx: &mut huxflux_store::Tx<'_>| {
        set_role(tx, leader, Role::Leader, None)?;
        set_access(tx, Caller::User, Scope::Agent(leader), Some(has))
    };
    hub.write(prepare).await.unwrap();
    let caller = Caller::Agent(Subject { agent: leader, project: None });
    let new = huxflux_agents::NewAgent { access: wanted, ..new_agent(to, "worker") };
    match hub.write(move |tx| create_agent(tx, caller, new)).await {
        Ok(Attempted::Done(_)) => Ok(()),
        Ok(Attempted::NotAllowed(decision)) => panic!("{decision:?}"),
        Err(error) => Err(error.code().to_owned()),
    }
}

fn more() -> Result<(), String> {
    Err("more_access".into())
}

#[tokio::test]
async fn full_access_to_a_sandbox_is_only_what_that_sandbox_can_reach() {
    let hub = hub();
    hub.write(move |tx| set_access(tx, Caller::User, Scope::Default, Some(ALL))).await.unwrap();
    let offline =
        ProfileContent { name: "Offline".into(), network: Network::Nothing, ..ProfileContent::default() };
    let offline = hub.write(move |tx| create_profile(tx, Caller::User, offline)).await.unwrap();
    let closed = sandbox(&hub, "closed", AccessLevel::Limited, Some(offline)).await;
    let open = sandbox(&hub, "open", AccessLevel::Full, None).await;
    for has in [ALL, ALL_OF_SANDBOX] {
        for wanted in [None, Some(ALL_OF_SANDBOX)] {
            assert_eq!(start(&hub, (closed, has), (closed, wanted)).await, Ok(()), "{has:?} {wanted:?}");
            assert_eq!(start(&hub, (open, has), (closed, wanted)).await, Ok(()), "{has:?} {wanted:?}");
            assert_eq!(start(&hub, (closed, has), (open, wanted)).await, more(), "{has:?} {wanted:?}");
        }
    }
    // Nor does it lead out of there, to a computer of the user.
    let laptop = hub.pair().await;
    assert_eq!(start(&hub, (open, ALL), (laptop, Some(ALL))).await, more());
}

#[tokio::test]
async fn full_access_to_one_machine_does_not_count_on_another() {
    let hub = hub();
    hub.write(move |tx| set_access(tx, Caller::User, Scope::Default, Some(ALL))).await.unwrap();
    let (laptop, server) = (hub.pair().await, hub.pair().await);
    let limited = access(RunsIn::Machine, AccessLevel::Limited, None);
    for wanted in [None, Some(ALL)] {
        assert_eq!(start(&hub, (laptop, ALL), (laptop, wanted)).await, Ok(()));
        assert_eq!(start(&hub, (laptop, ALL), (server, wanted)).await, more());
    }
    assert_eq!(start(&hub, (laptop, ALL), (server, Some(limited))).await, Ok(()));
}

#[tokio::test]
async fn a_credential_of_a_sandbox_is_not_for_leaders_outside() {
    let hub = hub();
    hub.write(move |tx| set_access(tx, Caller::User, Scope::Default, Some(ALL))).await.unwrap();
    let laptop = hub.pair().await;
    let open = sandbox(&hub, "open", AccessLevel::Full, None).await;
    assert_eq!(start(&hub, (laptop, ALL), (open, None)).await, Ok(()));
    let hosts = vec!["api.example.com".parse().unwrap()];
    let content =
        CredentialContent { name: "Mail".into(), hosts, sent_as: SentAs::Bearer, variables: Vec::new() };
    let new = NewCredential { content, secret: Some("x".into()) };
    let give = move |tx: &mut huxflux_store::Tx<'_>| {
        let id = create_credential(tx, Caller::User, new)?;
        give_credential(tx, Caller::User, id, GivenTo::Machine(open))
    };
    hub.write(give).await.unwrap();
    assert_eq!(start(&hub, (laptop, ALL), (open, None)).await, more());
    assert_eq!(start(&hub, (open, ALL), (open, None)).await, Ok(()), "it has the credential itself");
}
