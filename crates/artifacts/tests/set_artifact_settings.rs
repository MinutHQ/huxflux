use std::sync::Arc;

use crate::support::{User, hub, maker, run};
use huxflux_agents::is_active;
use huxflux_artifacts::{ArtifactSettings, TOOL_NAMES, set_artifact_settings, settings, tools};
use huxflux_tools::{Tools, offer_tools, tool_names};

#[tokio::test]
async fn without_the_tools_agents_hear_nothing_of_artifacts() {
    let hub = hub();
    let maker = maker(&hub).await;
    let offered = Arc::new(Tools::new(tools(&hub.live, &hub.files), is_active).unwrap());
    run(&hub, move |tx| offer_tools(tx, &offered)).await.unwrap();
    let names = async || hub.read(move |connection| tool_names(connection, maker.agent)).await;
    assert_eq!(
        hub.read(settings).await,
        ArtifactSettings { tools: true, max_mb: 50, hidden: vec![], name: String::new() }
    );
    assert_eq!(names().await, TOOL_NAMES);

    let off =
        ArtifactSettings { tools: false, max_mb: 7, hidden: vec![".well-known".into()], name: "Ada".into() };
    let caller = maker.caller();
    let new = off.clone();
    assert_eq!(run(&hub, move |tx| set_artifact_settings(tx, caller, &new)).await, Err("user_only"));
    let new = ArtifactSettings { name: " Ada ".into(), ..off.clone() };
    run(&hub, move |tx| set_artifact_settings(tx, User, &new)).await.unwrap();
    assert_eq!(hub.read(settings).await, off);
    assert_eq!(names().await, [""; 0]);
    let wrong = ArtifactSettings { tools: true, max_mb: 0, hidden: vec![], name: String::new() };
    assert_eq!(run(&hub, move |tx| set_artifact_settings(tx, User, &wrong)).await, Err("invalid_settings"));
    assert_eq!(hub.read(settings).await, off, "nothing of it was saved");
}
