#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

mod support;

use std::sync::Arc;

use huxflux_kernel::AgentId;
use huxflux_testkit::Knock;
use huxflux_tools::{Role, Tool, Tools, offer_tools, set_role, tool_names};
use support::{always, hub, knock};

#[tokio::test]
async fn an_agent_has_the_tools_of_its_role_in_this_version_of_the_hub() {
    let hub = hub();
    let (worker, leader) = (AgentId::generate(), AgentId::generate());
    hub.write(move |tx| set_role(tx, leader, Role::Leader, None)).await.unwrap();
    let names = async |agent| hub.read(move |connection| tool_names(connection, agent)).await;
    assert_eq!(names(worker).await, [""; 0]);

    let tools: Vec<Box<dyn Tool>> = vec![
        Box::new(Knock { name: "ring", roles: vec![Role::Leader] }),
        Box::new(Knock { name: "knock", roles: Role::ALL.to_vec() }),
    ];
    let tools = Tools::new(tools, always).unwrap();
    hub.write(move |tx| offer_tools(tx, &tools)).await.unwrap();
    assert_eq!(names(worker).await, ["knock"]);
    assert_eq!(names(leader).await, ["knock", "ring"]);

    let fewer = knock(&[Role::Leader]);
    hub.write(move |tx| offer_tools(tx, &Arc::clone(&fewer))).await.unwrap();
    assert_eq!(names(worker).await, [""; 0]);
    assert_eq!(names(leader).await, ["knock"]);
}

#[test]
fn two_tools_cannot_have_one_name() {
    let twice = || Box::new(Knock { name: "knock", roles: vec![] }) as Box<dyn Tool>;
    assert_eq!(Tools::new(vec![twice(), twice()], always).err().unwrap().code(), "tool_twice");
}
