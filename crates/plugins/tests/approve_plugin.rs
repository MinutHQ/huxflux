use crate::support::{about, add, agent, approve, copy, hub, id, shown};
use huxflux_kernel::AgentId;
use huxflux_plugins::{Approval, approve_plugin};
use huxflux_policy::Caller;
use huxflux_tools::{Audience, tool_names};

#[tokio::test]
async fn only_what_the_user_was_shown_is_approved() {
    let hub = hub();
    add(&hub, copy("one", &about("a", "", &["a_x"], ""))).await.unwrap();
    // While the user reads, the plugin changes.
    add(&hub, copy("two", &about("a", "\"example.com\"", &["a_x"], ""))).await.unwrap();
    assert_eq!(approve(&hub, "acme.a", "one").await.unwrap_err().code(), "plugin_changed");
    assert!(shown(&hub, "acme.a").await.current.is_none());
    assert_eq!(approve(&hub, "acme.b", "one").await.unwrap_err().code(), "plugin_not_found");
}

#[tokio::test]
async fn the_user_chooses_who_gets_its_tools() {
    let hub = hub();
    add(&hub, copy("one", &about("a", "", &["a_x"], ""))).await.unwrap();
    let audience = Some(Audience { leaders_only: true, project: None });
    let approval = Approval { copy: "one".into(), audience };
    hub.write(move |tx| approve_plugin(tx, Caller::User, &id("acme.a"), &approval)).await.unwrap();
    let agent = AgentId::generate();
    assert_eq!(hub.read(move |connection| tool_names(connection, agent)).await, [""; 0]);
    assert!(shown(&hub, "acme.a").await.audience.leaders_only);
}

#[tokio::test]
async fn two_plugins_can_not_do_the_same() {
    let hub = hub();
    let host = "[code_host]\naddress = \"https://code.example.com\"\nname = \"Code\"\npull = \"change\"\n\
                pull_path = \"/{repository}/{number}\"";
    for name in ["a", "b"] {
        let manifest = format!("{}{host}", about(name, "", &[], ""));
        add(&hub, copy(name, &manifest)).await.unwrap();
    }
    approve(&hub, "acme.a", "a").await.unwrap();
    assert_eq!(approve(&hub, "acme.b", "b").await.unwrap_err().code(), "plugin_twice");
    assert!(!shown(&hub, "acme.b").await.is_on);
}

#[tokio::test]
async fn no_agent_approves_a_plugin() {
    let hub = hub();
    add(&hub, copy("one", &about("a", "", &["a_x"], ""))).await.unwrap();
    let (agent, approval) = (agent(), Approval { copy: "one".into(), audience: None });
    let error = hub.store.write(move |tx| approve_plugin(tx, agent, &id("acme.a"), &approval)).await;
    assert_eq!(error.unwrap_err().code(), "user_only");
}
