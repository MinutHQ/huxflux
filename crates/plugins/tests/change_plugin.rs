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

fn with_code_host(self_hosted: bool) -> String {
    let text = format!(
        "permissions.secrets = [\"A_KEY\"]\nabout_secrets.A_KEY = \"See {{address}}/tokens.\"\n[code_host]\n\
         address = \"https://code.example.com\"\nself_hosted = {self_hosted}\nname = \"Code\"\n\
         pull = \"change\"\npull_path = \"/{{repository}}/{{number}}\""
    );
    about("a", "\"other.example.com\"", &[], "") + &text
}

fn place(address: &str) -> PluginChange {
    PluginChange { address: Some(address.parse().unwrap()), ..PluginChange::default() }
}

#[tokio::test]
async fn a_key_for_one_code_host_never_reaches_another() {
    let hub = hub();
    add(&hub, copy("one", &with_code_host(true))).await.unwrap();
    // Before it is approved, so that the user sees what they approve.
    change(&hub, place("https://code.my.lan:8443/git")).await.unwrap();
    let waiting = shown(&hub, "acme.a").await.waiting.unwrap();
    assert_eq!(waiting.code_host.unwrap().address, "https://code.my.lan:8443/git");
    assert_eq!(waiting.network, ["other.example.com", "code.my.lan:8443"]);
    assert_eq!(waiting.about_secrets["A_KEY"], "See https://code.my.lan:8443/git/tokens.");
    approve(&hub, "acme.a", "one").await.unwrap();

    change(&hub, secret("A_KEY", Some("x"))).await.unwrap();
    change(&hub, place("https://code.my.lan:8443/git/")).await.unwrap();
    assert_eq!(shown(&hub, "acme.a").await.missing_secrets, [""; 0], "that is the same place");
    for other in ["https://code.my.lan:8443", "https://code.example.com"] {
        change(&hub, place(other)).await.unwrap();
        assert_eq!(shown(&hub, "acme.a").await.missing_secrets, ["A_KEY"], "{other}");
        let both =
            PluginChange { address: Some("https://new.lan".parse().unwrap()), ..secret("A_KEY", Some("y")) };
        change(&hub, both).await.unwrap();
        assert_eq!(shown(&hub, "acme.a").await.missing_secrets, [""; 0], "its new key counts");
    }
}

#[tokio::test]
async fn an_update_for_another_code_host_gets_no_key() {
    let hub = hub();
    add(&hub, copy("one", &with_code_host(true))).await.unwrap();
    approve(&hub, "acme.a", "one").await.unwrap();
    change(&hub, secret("A_KEY", Some("x"))).await.unwrap();
    let other = with_code_host(true).replace("code.example.com", "code.elsewhere.com");
    add(&hub, copy("two", &other)).await.unwrap();
    assert_eq!(shown(&hub, "acme.a").await.missing_secrets, [""; 0], "it waits, and the old one goes on");
    approve(&hub, "acme.a", "two").await.unwrap();
    assert_eq!(shown(&hub, "acme.a").await.missing_secrets, ["A_KEY"]);
}

#[tokio::test]
async fn only_a_plugin_that_says_so_can_be_moved() {
    let hub = hub();
    add(&hub, copy("one", &with_code_host(false))).await.unwrap();
    assert_eq!(change(&hub, place("https://code.my.lan")).await.unwrap_err().code(), "fixed_address");
}
