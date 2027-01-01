use huxflux_kernel::ProjectId;
use huxflux_policy::{Caller, Scope};
use huxflux_profiles::{Access, access_of, copy_access, give_access};
use huxflux_protocol::{AccessLevel, Browser, Network, RunsIn};

use crate::support::{FULL, content, hub, restricted, someone};

#[tokio::test]
async fn a_worker_follows_its_project_if_that_is_not_more_than_its_leader_has() {
    let project = ProjectId::generate();
    let (hub, leader, worker) = (hub(), someone(Some(project)), someone(Some(project)));
    hub.write(move |tx| give_access(tx, Caller::Agent(leader), worker, None)).await.unwrap();
    assert_eq!(hub.event_kinds().await, [] as [String; 0]);
    hub.set(Scope::Project(project), FULL).await;
    assert_eq!(hub.read(move |connection| access_of(connection, worker)).await, FULL);
}

#[tokio::test]
async fn a_limited_leader_passes_its_limits_on() {
    let project = ProjectId::generate();
    let (hub, leader, worker) = (hub(), someone(Some(project)), someone(Some(project)));
    hub.set(Scope::Project(project), FULL).await;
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
    for wanted in [FULL, restricted(Some(more))] {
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
    hub.write(move |tx| give_access(tx, Caller::User, agent, Some(FULL))).await.unwrap();
    assert_eq!(hub.read(move |connection| access_of(connection, agent)).await, FULL);
}

fn open(runs_in: RunsIn, level: AccessLevel) -> Access {
    Access { runs_in, level, profile: None, browser: Browser::None }
}

/// The worker of a limited leader doesn't get what its project allows, and one of a leader in a sandbox stays in one.
#[tokio::test]
async fn without_a_choice_a_worker_gets_no_more_than_its_leader_and_its_project_allow() {
    use AccessLevel::{Full, Limited};
    use RunsIn::{CloudSandbox, LocalSandbox, Machine};
    for (project_has, leader_has, worker_gets) in [
        (open(Machine, Full), open(Machine, Limited), Some(open(Machine, Limited))),
        (open(Machine, Full), open(LocalSandbox, Full), Some(open(LocalSandbox, Full))),
        (open(Machine, Limited), open(CloudSandbox, Full), Some(open(CloudSandbox, Limited))),
        (open(Machine, Limited), open(LocalSandbox, Limited), Some(open(LocalSandbox, Limited))),
        (open(LocalSandbox, Limited), open(Machine, Full), Some(open(LocalSandbox, Limited))),
        (open(LocalSandbox, Full), open(Machine, Limited), Some(open(LocalSandbox, Limited))),
        (open(CloudSandbox, Full), open(LocalSandbox, Full), None),
    ] {
        let project = ProjectId::generate();
        let (hub, leader, worker) = (hub(), someone(Some(project)), someone(Some(project)));
        hub.set(Scope::Project(project), project_has).await;
        hub.set(Scope::Agent(leader.agent), leader_has).await;
        let given = hub.write(move |tx| give_access(tx, Caller::Agent(leader), worker, None)).await;
        let text = format!("{project_has:?} {leader_has:?}");
        let Some(expected) = worker_gets else {
            assert_eq!(given.unwrap_err().code(), "more_access", "{text}");
            continue;
        };
        given.unwrap();
        assert_eq!(hub.read(move |connection| access_of(connection, worker)).await, expected, "{text}");
    }
}

#[tokio::test]
async fn nobody_gets_the_users_chrome_from_another_agent() {
    let (hub, leader, worker) = (hub(), someone(None), someone(None));
    let chrome = Access { browser: Browser::Chrome, ..restricted(None) };
    hub.set(Scope::Agent(leader.agent), chrome).await;
    let wanted = hub.write(move |tx| give_access(tx, Caller::Agent(leader), worker, Some(chrome))).await;
    assert_eq!(wanted.unwrap_err().code(), "more_access");
    hub.write(move |tx| give_access(tx, Caller::Agent(leader), worker, None)).await.unwrap();
    assert_eq!(hub.read(move |connection| access_of(connection, worker)).await.browser, Browser::None);

    hub.write(move |tx| copy_access(tx, Caller::User, leader.agent, worker.agent)).await.unwrap();
    assert_eq!(hub.read(move |connection| access_of(connection, worker)).await.browser, Browser::Own);
}
