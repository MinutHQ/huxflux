#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

mod support;

use huxflux_kernel::{AgentId, ProjectId};
use huxflux_policy::{Attempted, Caller, Level, Scope, set_level, waiting_requests};
use huxflux_tools::{Role, set_role};
use support::{call, hub, knock, token_for};

#[tokio::test]
async fn a_role_decides_what_the_agent_can_call_and_its_project_counts() {
    let (hub, tools) = (hub(), knock(&[Role::Leader]));
    let (agent, project) = (AgentId::generate(), ProjectId::generate());
    let token = token_for(&hub, agent).await;
    assert_eq!(call(&hub, &tools, &token, "a").await, Err("unknown_tool"));

    hub.write(move |tx| set_role(tx, agent, Role::Leader, Some(project))).await.unwrap();
    assert!(matches!(call(&hub, &tools, &token, "a").await, Ok(Attempted::NotAllowed(_))), "same token");
    let waiting = hub.read(waiting_requests).await;
    let asked: Vec<_> = waiting.iter().map(|request| (request.agent, request.project)).collect();
    assert_eq!(asked, [(agent, Some(project))]);

    let scope = Scope::Project(project);
    let action = huxflux_policy::Action::StartProject;
    hub.write(move |tx| set_level(tx, Caller::User, scope, action, Some(Level::Always))).await.unwrap();
    assert!(matches!(call(&hub, &tools, &token, "b").await, Ok(Attempted::Done(_))));

    hub.write(move |tx| set_role(tx, agent, Role::Worker, None)).await.unwrap();
    assert_eq!(call(&hub, &tools, &token, "b").await, Err("unknown_tool"));
}
