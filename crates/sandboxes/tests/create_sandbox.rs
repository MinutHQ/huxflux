use huxflux_kernel::{AgentId, ProfileId};
use huxflux_policy::{Caller, Subject};
use huxflux_protocol::{Isolation, Limits, Network};
use huxflux_sandboxes::{NewSandbox, check_fits, create_sandbox, is_sandbox};

use crate::support::{World, new};

#[tokio::test]
async fn it_is_a_machine_that_only_the_user_can_make() {
    let world = World::new();
    world.create(None).await;
    let machine = world.all().await[0].machine;
    assert!(world.hub.read(move |connection| is_sandbox(connection, machine)).await);

    let agent = Caller::Agent(Subject { agent: AgentId::generate(), project: None });
    let unknown = NewSandbox { kind: "other".into(), ..new(None) };
    for (caller, new, code) in [
        (agent, new(None), "user_only"),
        (Caller::User, unknown, "unknown_sandbox_kind"),
        (Caller::User, new(Some(ProfileId::generate())), "profile_not_found"),
    ] {
        let kinds = world.kinds();
        let made = world.hub.write(move |tx| create_sandbox(tx, caller, &kinds, new)).await;
        assert_eq!(made.unwrap_err().code(), code);
    }
    assert_eq!(world.all().await.len(), 1);
}

#[tokio::test]
async fn an_agent_that_may_reach_less_can_not_work_there() {
    let world = World::new();
    let profile = world.profile(Network::Hosts(vec!["a.dev".parse().unwrap()])).await;
    world.create(Some(profile)).await;
    let machine = world.all().await[0].machine;
    let limits = |isolation, network| Limits { isolation, network, ..Limits::default() };
    for (agent, fits) in [
        (Limits::as_you(), true),
        (limits(Isolation::LocalSandbox, Network::Everything), true),
        (limits(Isolation::LocalSandbox, Network::Hosts(vec!["a.dev".parse().unwrap()])), true),
        (limits(Isolation::LocalSandbox, Network::Hosts(vec!["b.dev".parse().unwrap()])), false),
        (limits(Isolation::LocalSandbox, Network::Nothing), false),
    ] {
        let checked = {
            let agent = agent.clone();
            world.hub.read(move |connection| Ok(check_fits(connection, machine, &agent))).await
        };
        assert_eq!(checked.is_ok(), fits, "{agent:?}: {checked:?}");
    }
}
