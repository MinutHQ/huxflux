use huxflux_kernel::ProjectId;
use huxflux_policy::{Caller, Scope};
use huxflux_profiles::{access_of, give_access};
use huxflux_protocol::Network;

use crate::support::{AS_YOU, content, hub, restricted, someone};

#[tokio::test]
async fn a_worker_follows_its_project_if_that_is_not_more_than_its_leader_has() {
    let project = ProjectId::generate();
    let (hub, leader, worker) = (hub(), someone(Some(project)), someone(Some(project)));
    hub.write(move |tx| give_access(tx, Caller::Agent(leader), worker, None)).await.unwrap();
    assert_eq!(hub.event_kinds().await, [] as [String; 0]);
    hub.set(Scope::Project(project), AS_YOU).await;
    assert_eq!(hub.read(move |connection| access_of(connection, worker)).await, AS_YOU);
}

#[tokio::test]
async fn a_limited_leader_passes_its_limits_on() {
    let project = ProjectId::generate();
    let (hub, leader, worker) = (hub(), someone(Some(project)), someone(Some(project)));
    hub.set(Scope::Project(project), AS_YOU).await;
    let id = hub.profile(content("Offline", &[], Network::Nothing)).await;
    hub.set(Scope::Agent(leader.agent), restricted(Some(id))).await;
    hub.write(move |tx| give_access(tx, Caller::Agent(leader), worker, None)).await.unwrap();
    assert_eq!(hub.read(move |connection| access_of(connection, worker)).await, restricted(Some(id)));
}

#[tokio::test]
async fn a_leader_can_give_less_and_never_more() {
    let (hub, leader, worker) = (hub(), someone(None), someone(None));
    let less = hub.profile(content("Offline", &[], Network::Nothing)).await;
    let more = hub.profile(content("Open", &[], Network::Everything)).await;
    for wanted in [AS_YOU, restricted(Some(more))] {
        let given = hub.write(move |tx| give_access(tx, Caller::Agent(leader), worker, Some(wanted))).await;
        assert_eq!(given.unwrap_err().code(), "more_access");
    }
    let wanted = Some(restricted(Some(less)));
    hub.write(move |tx| give_access(tx, Caller::Agent(leader), worker, wanted)).await.unwrap();
    assert_eq!(hub.read(move |connection| access_of(connection, worker)).await, restricted(Some(less)));
}

#[tokio::test]
async fn the_user_can_give_anything() {
    let (hub, agent) = (hub(), someone(None));
    hub.write(move |tx| give_access(tx, Caller::User, agent, Some(AS_YOU))).await.unwrap();
    assert_eq!(hub.read(move |connection| access_of(connection, agent)).await, AS_YOU);
}
