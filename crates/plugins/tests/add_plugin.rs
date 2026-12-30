use crate::support::{about, add, agent, approve, copy, hub, shown};
use huxflux_kernel::AgentId;
use huxflux_plugins::{PluginCopy, add_plugin};
use huxflux_tools::tool_names;

#[tokio::test]
async fn nothing_is_added_before_the_user_approves() {
    let hub = hub();
    let agent = AgentId::generate();
    let tools = async || hub.read(move |connection| tool_names(connection, agent)).await;
    add(&hub, copy("one", &about("a", "", &["a_x"], ""))).await.unwrap();
    let new = shown(&hub, "acme.a").await;
    assert!(new.current.is_none() && !new.is_on && tools().await.is_empty());
    let waiting = new.waiting.unwrap();
    assert_eq!((waiting.copy.as_str(), waiting.tools[0].name.as_str()), ("one", "a_x"));

    approve(&hub, "acme.a", "one").await.unwrap();
    assert_eq!(tools().await, ["a_x"]);
}

#[tokio::test]
async fn an_update_waits_if_it_asks_for_more_or_comes_from_elsewhere() {
    let hub = hub();
    add(&hub, copy("one", &about("a", "", &["a_x"], ""))).await.unwrap();
    approve(&hub, "acme.a", "one").await.unwrap();

    add(&hub, copy("two", &about("a", "", &["a_y"], ""))).await.unwrap();
    assert_eq!(shown(&hub, "acme.a").await.current.unwrap().copy, "two");
    add(&hub, copy("three", &about("a", "\"example.com\"", &["a_z"], ""))).await.unwrap();
    let other = PluginCopy { origin: "/other".into(), ..copy("four", &about("a", "", &["a_z"], "")) };
    let waits = async |copy: &str| {
        let plugin = shown(&hub, "acme.a").await;
        assert_eq!((plugin.current.unwrap().copy, plugin.waiting.unwrap().copy), ("two".into(), copy.into()));
        let agent = AgentId::generate();
        assert_eq!(hub.read(move |connection| tool_names(connection, agent)).await, ["a_y"]);
    };
    waits("three").await;
    add(&hub, other).await.unwrap();
    waits("four").await;
}

#[tokio::test]
async fn no_agent_installs_a_plugin() {
    let hub = hub();
    let agent = agent();
    let new = copy("one", &about("a", "", &["a_x"], ""));
    let error = hub.store.write(move |tx| add_plugin(tx, agent, new)).await.unwrap_err();
    assert_eq!(error.code(), "user_only");
}
