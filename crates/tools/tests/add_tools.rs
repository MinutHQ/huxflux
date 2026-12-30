use crate::support::{added, hub, knock};
use huxflux_kernel::{AgentId, ProjectId};
use huxflux_tools::{Audience, Role, add_tools, offer_tools, set_role, tool_names};

const ALL: Audience = Audience { leaders_only: false, project: None };

#[tokio::test]
async fn only_the_chosen_agents_get_added_tools_after_the_hubs_own() {
    let (hub, tools) = (hub(), knock(&Role::ALL));
    let (worker, leader, outside) = (AgentId::generate(), AgentId::generate(), AgentId::generate());
    let project = ProjectId::generate();
    hub.write(move |tx| {
        offer_tools(tx, &tools)?;
        set_role(tx, worker, Role::WorkerWithTask, Some(project))?;
        set_role(tx, leader, Role::Leader, Some(project))?;
        add_tools(tx, "a", &[added("b_all"), added("a_all")], ALL)?;
        add_tools(tx, "b", &[added("lead")], Audience { leaders_only: true, project: None })?;
        add_tools(tx, "c", &[added("inside")], Audience { leaders_only: false, project: Some(project) })
    })
    .await
    .unwrap();
    let names = async |agent| hub.read(move |connection| tool_names(connection, agent)).await;
    assert_eq!(names(outside).await, ["knock", "a_all", "b_all"]);
    assert_eq!(names(worker).await, ["knock", "a_all", "b_all", "inside"]);
    assert_eq!(names(leader).await, ["knock", "a_all", "b_all", "inside", "lead"]);

    hub.write(|tx| add_tools(tx, "a", &[], ALL)).await.unwrap();
    assert_eq!(names(outside).await, ["knock"]);
}

#[tokio::test]
async fn nobody_can_take_the_place_of_a_tool() {
    let (hub, tools) = (hub(), knock(&Role::ALL));
    hub.write(move |tx| offer_tools(tx, &tools)).await.unwrap();
    hub.write(|tx| add_tools(tx, "a", &[added("mine")], ALL)).await.unwrap();
    for name in ["knock", "mine", "not a name"] {
        let error = hub.write(move |tx| add_tools(tx, "b", &[added(name)], ALL)).await.unwrap_err();
        assert!(["tool_twice", "invalid_tool"].contains(&error.code()), "{name}: {error}");
    }
    hub.write(|tx| add_tools(tx, "a", &[added("mine")], ALL)).await.unwrap();

    // A newer hub has a tool of this name itself.
    hub.write(|tx| add_tools(tx, "b", &[added("ring")], ALL)).await.unwrap();
    let newer = crate::support::named("ring", &Role::ALL);
    hub.write(move |tx| offer_tools(tx, &newer)).await.unwrap();
    let agent = AgentId::generate();
    assert_eq!(hub.read(move |connection| tool_names(connection, agent)).await, ["ring", "mine"]);
}
