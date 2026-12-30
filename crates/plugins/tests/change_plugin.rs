use std::collections::BTreeMap;

use crate::support::{about, add, agent, approve, copy, hub, id, shown};
use huxflux_kernel::{AgentId, ApiKey, Result};
use huxflux_plugins::{PluginChange, change_plugin};
use huxflux_policy::Caller;
use huxflux_testkit::Hub;
use huxflux_tools::tool_names;

async fn change(hub: &Hub, change: PluginChange) -> Result<()> {
    hub.store.write(move |tx| change_plugin(tx, Caller::User, &id("acme.a"), &change)).await
}

fn turn(on: bool) -> PluginChange {
    PluginChange { on: Some(on), ..PluginChange::default() }
}

fn secret(name: &str, value: Option<&str>) -> PluginChange {
    let value = value.map(|value| ApiKey::try_from(value.to_owned()).unwrap());
    PluginChange { secrets: BTreeMap::from([(name.into(), value)]), ..PluginChange::default() }
}

#[tokio::test]
async fn one_that_is_off_adds_nothing() {
    let hub = hub();
    let agent = AgentId::generate();
    add(&hub, copy("one", &about("a", "", &["a_x"], ""))).await.unwrap();
    assert_eq!(change(&hub, turn(true)).await.unwrap_err().code(), "not_approved");
    approve(&hub, "acme.a", "one").await.unwrap();
    change(&hub, turn(false)).await.unwrap();
    assert_eq!(hub.read(move |connection| tool_names(connection, agent)).await, [""; 0]);
    change(&hub, turn(true)).await.unwrap();
    assert_eq!(hub.read(move |connection| tool_names(connection, agent)).await, ["a_x"]);
}

#[tokio::test]
async fn it_gets_only_the_keys_it_asks_for_and_nobody_can_read_them() {
    let hub = hub();
    let manifest =
        about("a", "", &["a_x"], "").replace("[[tools]]", "permissions.secrets = [\"A_KEY\"]\n[[tools]]");
    add(&hub, copy("one", &manifest)).await.unwrap();
    approve(&hub, "acme.a", "one").await.unwrap();
    assert_eq!(shown(&hub, "acme.a").await.missing_secrets, ["A_KEY"]);
    assert_eq!(change(&hub, secret("B_KEY", Some("x"))).await.unwrap_err().code(), "unknown_secret");

    let mut events = hub.store.subscribe();
    change(&hub, secret("A_KEY", Some("very-secret"))).await.unwrap();
    let plugin = shown(&hub, "acme.a").await;
    assert_eq!(plugin.missing_secrets, [""; 0]);
    assert!(!format!("{plugin:?}{:?}", events.try_recv().unwrap()).contains("very-secret"));
    change(&hub, secret("A_KEY", None)).await.unwrap();
    assert_eq!(shown(&hub, "acme.a").await.missing_secrets, ["A_KEY"]);
}

#[tokio::test]
async fn no_agent_changes_a_plugin() {
    let hub = hub();
    let agent = agent();
    let error = hub.store.write(move |tx| change_plugin(tx, agent, &id("acme.a"), &turn(true))).await;
    assert_eq!(error.unwrap_err().code(), "user_only");
}
