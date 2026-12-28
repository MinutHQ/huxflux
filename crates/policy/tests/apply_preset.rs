#![expect(clippy::unwrap_used, clippy::panic, reason = "a failed test should stop here")]

mod support;

use huxflux_policy::{Action, Caller, Level, Preset, Scope, apply_preset, levels_for};
use support::{alone, hub, in_project};

#[tokio::test]
async fn a_project_can_differ_from_the_default() {
    let (hub, me) = (hub(), in_project());
    let scope = Scope::Project(me.project.unwrap());
    hub.write(move |tx| apply_preset(tx, Caller::User, scope, Preset::Supervised)).await.unwrap();
    let levels = hub.store.read(move |connection| levels_for(connection, me)).await.unwrap();
    assert_eq!(levels.len(), Action::ALL.len());
    assert!(levels.iter().all(|(_, level)| *level == Level::Ask));

    let other = hub.store.read(move |connection| levels_for(connection, alone())).await.unwrap();
    assert!(other.contains(&(Action::StartWorker, Level::Always)), "others keep the default");
}

#[tokio::test]
async fn an_agent_cannot_apply_a_preset() {
    let (hub, me) = (hub(), alone());
    let apply = |caller, scope| hub.write(move |tx| apply_preset(tx, caller, scope, Preset::Autonomous));
    let as_agent = apply(Caller::Agent(me), Scope::Default).await;
    assert_eq!(as_agent.unwrap_err().code(), "user_only");
    let for_agent = apply(Caller::User, Scope::Agent(me.agent)).await;
    assert_eq!(for_agent.unwrap_err().code(), "preset_scope");
    assert_eq!(hub.events().await, []);
}
