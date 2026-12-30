use huxflux_kernel::{ProfileId, ProjectId};
use huxflux_policy::{Caller, Scope};
use huxflux_profiles::{access_in, access_of, limits_of, set_access};
use huxflux_protocol::{Isolation, Limits, Network};

use crate::support::{AS_YOU, content, hub, restricted, someone};

#[tokio::test]
async fn without_a_choice_agents_are_restricted() {
    let (hub, agent) = (hub(), someone(None));
    let limits = hub.read(move |connection| limits_of(connection, agent)).await;
    assert_eq!(limits.isolation, Isolation::Restricted);
    assert_eq!(limits.change, [] as [String; 0]);
    assert!(matches!(limits.network, Network::Hosts(hosts) if !hosts.is_empty()));
}

#[tokio::test]
async fn the_closest_choice_counts() {
    let project = ProjectId::generate();
    let (hub, agent) = (hub(), someone(Some(project)));
    let id = hub.profile(content("Docs", &[], Network::Nothing)).await;
    let steps = [
        (Scope::Default, AS_YOU),
        (Scope::Project(project), restricted(None)),
        (Scope::Agent(agent.agent), restricted(Some(id))),
    ];
    for (scope, access) in steps {
        hub.set(scope, access).await;
        assert_eq!(hub.read(move |connection| access_of(connection, agent)).await, access);
    }
    hub.write(move |tx| set_access(tx, Caller::User, Scope::Agent(agent.agent), None)).await.unwrap();
    let info =
        hub.read(move |connection| access_in(connection, Scope::Agent(agent.agent), Some(agent))).await;
    assert_eq!((info.chosen, info.applies), (None, restricted(None)));

    let other = someone(None);
    assert_eq!(hub.read(move |connection| limits_of(connection, other)).await, Limits::as_you());
}

#[tokio::test]
async fn an_agent_can_not_choose_and_a_profile_must_exist() {
    let (hub, agent) = (hub(), someone(None));
    let scope = Scope::Agent(agent.agent);
    for access in [Some(AS_YOU), Some(restricted(None)), None] {
        let error =
            hub.write(move |tx| set_access(tx, Caller::Agent(agent), scope, access)).await.unwrap_err();
        assert_eq!(error.code(), "user_only");
    }
    let missing = Some(restricted(Some(ProfileId::generate())));
    let error = hub.write(move |tx| set_access(tx, Caller::User, scope, missing)).await.unwrap_err();
    assert_eq!(error.code(), "profile_not_found");
}
