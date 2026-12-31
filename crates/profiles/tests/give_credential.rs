use huxflux_kernel::MachineId;
use huxflux_kernel::{CredentialId, ProjectId};
use huxflux_policy::{Caller, Scope};
use huxflux_profiles::{
    CredentialContent, GivenTo, NewCredential, SentAs, create_credential, credential_uses, give_credential,
    given_on, limits_of, limits_on, note_turn, take_back_credential,
};
use huxflux_protocol::Limits;

use crate::support::{AS_YOU, Hub, credential, hub, restricted, someone};

async fn save(hub: &Hub, new: NewCredential) -> CredentialId {
    hub.write(move |tx| create_credential(tx, Caller::User, new)).await.unwrap()
}

async fn give(hub: &Hub, id: CredentialId, to: GivenTo) {
    hub.write(move |tx| give_credential(tx, Caller::User, id, to)).await.unwrap();
}

fn names(limits: &Limits) -> Vec<&str> {
    limits.credentials.iter().map(|one| one.name.as_str()).collect()
}

fn readable() -> NewCredential {
    let sent_as = SentAs::Variable { name: "DB_PASSWORD".into() };
    let content =
        CredentialContent { name: "Database".into(), hosts: Vec::new(), sent_as, variables: Vec::new() };
    NewCredential { content, secret: Some("x".into()) }
}

#[tokio::test]
async fn only_those_who_were_meant_get_it() {
    let hub = hub();
    let project = ProjectId::generate();
    let (one, colleague, other) = (someone(Some(project)), someone(Some(project)), someone(None));
    let machine = MachineId::generate();
    for (name, to) in [
        ("all", GivenTo::Everyone),
        ("project", GivenTo::Project(project)),
        ("agent", GivenTo::Agent(one.agent)),
        ("machine", GivenTo::Machine(machine)),
    ] {
        let id = save(&hub, credential(name, Some("x"))).await;
        give(&hub, id, to).await;
        give(&hub, id, to).await;
    }
    for (who, expected) in
        [(one, vec!["all", "project", "agent"]), (colleague, vec!["all", "project"]), (other, vec!["all"])]
    {
        assert_eq!(names(&hub.read(move |c| limits_of(c, who)).await), expected);
    }
    let there = hub.read(move |c| limits_on(c, other, machine)).await;
    assert_eq!(names(&there), ["all", "machine"]);
    let given = hub.read(move |c| given_on(c, machine)).await;
    assert_eq!(given.iter().map(|one| one.name.as_str()).collect::<Vec<_>>(), ["all", "machine"]);
    let kinds = hub.event_kinds().await;
    assert_eq!(kinds.iter().filter(|kind| *kind == "credential.given").count(), 4, "again changes nothing");
}

#[tokio::test]
async fn an_agent_gives_nothing_away() {
    let hub = hub();
    let id = save(&hub, credential("A", Some("x"))).await;
    let agent = someone(None);
    let give =
        hub.write(move |tx| give_credential(tx, Caller::Agent(agent), id, GivenTo::Agent(agent.agent)));
    assert_eq!(give.await.unwrap_err().code(), "user_only");
    assert_eq!(names(&hub.read(move |c| limits_of(c, agent)).await), [""; 0]);
}

#[tokio::test]
async fn without_limits_only_what_programs_read_is_given() {
    let hub = hub();
    let agent = someone(None);
    for new in [credential("Hidden", Some("x")), readable()] {
        let id = save(&hub, new).await;
        give(&hub, id, GivenTo::Agent(agent.agent)).await;
    }
    for (access, hidden) in [(AS_YOU, 0), (restricted(None), 1)] {
        hub.set(Scope::Default, access).await;
        let limits = hub.read(move |c| limits_of(c, agent)).await;
        assert_eq!((limits.credentials.len(), limits.readable.len()), (hidden, 1));
        assert_eq!(limits.readable[0].variable, "DB_PASSWORD");
    }
}

#[tokio::test]
async fn the_user_sees_who_has_it_and_can_take_it_back() {
    let hub = hub();
    let agent = someone(None);
    let id = save(&hub, credential("A", Some("x"))).await;
    give(&hub, id, GivenTo::Everyone).await;
    give(&hub, id, GivenTo::Agent(agent.agent)).await;
    let known = hub.read(credential_uses).await.remove(0);
    let mut expected = vec!["default".to_owned(), agent.agent.to_string()];
    expected.sort();
    assert_eq!((known.given_to, known.last_turn_at_ms), (expected, None));
    hub.write(move |tx| note_turn(tx, &limits_of(tx.connection(), agent)?)).await.unwrap();
    assert!(hub.read(credential_uses).await[0].last_turn_at_ms.is_some());

    for from in [GivenTo::Everyone, GivenTo::Agent(agent.agent)] {
        assert_eq!(names(&hub.read(move |c| limits_of(c, agent)).await), ["A"]);
        let by_agent = Caller::Agent(agent);
        let refused = hub.write(move |tx| take_back_credential(tx, by_agent, id, from)).await;
        assert_eq!(refused.unwrap_err().code(), "user_only");
        hub.write(move |tx| take_back_credential(tx, Caller::User, id, from)).await.unwrap();
    }
    assert_eq!(names(&hub.read(move |c| limits_of(c, agent)).await), [""; 0]);
}
