use crate::support::{call, hub, knock, token_for};
use huxflux_kernel::AgentId;
use huxflux_policy::Attempted;
use huxflux_tools::{Role, is_on, offer_tools, prepare_call, tool_names, turn_tools};
use serde_json::json;

#[tokio::test]
async fn a_tool_that_is_off_is_neither_shown_nor_callable() {
    let (hub, tools) = (hub(), knock(&[Role::Worker]));
    let agent = AgentId::generate();
    let token = token_for(&hub, agent).await;
    let offered = tools.clone();
    hub.write(move |tx| offer_tools(tx, &offered)).await.unwrap();
    let names = async || hub.read(move |connection| tool_names(connection, agent)).await;
    let turn = async |on| hub.write(move |tx| turn_tools(tx, &["knock"], on)).await.unwrap();
    assert_eq!(names().await, ["knock"]);

    turn(false).await;
    turn(false).await;
    assert_eq!(names().await, [""; 0]);
    assert!(!hub.read(|connection| is_on(connection, "knock")).await);
    assert_eq!(call(&hub, &tools, &token, "a").await, Err("unknown_tool"));
    let prepared = prepare_call(&hub.store, &tools, token.reveal(), "knock", json!({})).await;
    assert_eq!(prepared.unwrap_err().code(), "unknown_tool");

    let restarted = tools.clone();
    hub.write(move |tx| offer_tools(tx, &restarted)).await.unwrap();
    assert_eq!(names().await, [""; 0], "a restart of the hub changes nothing");

    turn(true).await;
    assert_eq!(names().await, ["knock"]);
    assert!(matches!(call(&hub, &tools, &token, "a").await, Ok(Attempted::NotAllowed(_))));
}
