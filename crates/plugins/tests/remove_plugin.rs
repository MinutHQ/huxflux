use std::fs;

use crate::support::{Running, about, agent, approve, id, nothing, shown};
use huxflux_kernel::AgentId;
use huxflux_plugins::{plugins, remove_plugin};
use huxflux_policy::Caller;
use huxflux_tools::tool_names;

#[tokio::test]
async fn nothing_of_it_is_left() {
    let running = Running::start();
    running.install("a", &about("a", "", &["a_echo"], "")).await;
    running.until("acme.a", |plugin| plugin.is_running).await;
    let folder = running.place.path().join("hub/plugins");
    let count = |name: &str| fs::read_dir(folder.join(name)).unwrap().count();
    assert_eq!((count("copies"), count("data")), (1, 1));

    let agent = AgentId::generate();
    running.hub.write(|tx| remove_plugin(tx, Caller::User, &id("acme.a"))).await.unwrap();
    assert_eq!(running.hub.read(plugins).await, []);
    assert_eq!(running.hub.read(move |connection| tool_names(connection, agent)).await, [""; 0]);
    // The service does this too, at its own time.
    running.plugins.follow().await.unwrap();
    assert_eq!((count("copies"), count("data")), (0, 0));
    assert!(running.call("acme.a", "a_echo", nothing()).await.unwrap_err().contains("isn't running"));

    // Installed again, it needs approval again.
    let copy = running.add(&running.place.path().join("a")).await;
    assert!(shown(&running.hub, "acme.a").await.current.is_none());
    approve(&running.hub, "acme.a", &copy).await.unwrap();
    running.until("acme.a", |plugin| plugin.is_running).await;
}

#[tokio::test]
async fn no_agent_removes_a_plugin() {
    let hub = crate::support::hub();
    let agent = agent();
    let error = hub.store.write(move |tx| remove_plugin(tx, agent, &id("acme.a"))).await.unwrap_err();
    assert_eq!(error.code(), "user_only");
}
