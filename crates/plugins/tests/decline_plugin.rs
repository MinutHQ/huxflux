use crate::support::{about, add, approve, copy, hub, id, shown};
use huxflux_plugins::{decline_plugin, plugins};
use huxflux_policy::Caller;

#[tokio::test]
async fn an_update_is_forgotten_and_the_old_version_goes_on() {
    let hub = hub();
    let decline = async || hub.store.write(|tx| decline_plugin(tx, Caller::User, &id("acme.a"))).await;
    add(&hub, copy("one", &about("a", "", &["a_x"], ""))).await.unwrap();
    approve(&hub, "acme.a", "one").await.unwrap();
    add(&hub, copy("two", &about("a", "\"example.com\"", &["a_x"], ""))).await.unwrap();
    decline().await.unwrap();
    let plugin = shown(&hub, "acme.a").await;
    assert!(plugin.waiting.is_none() && plugin.is_on);
    assert_eq!(plugin.current.unwrap().copy, "one");
    assert_eq!(decline().await.unwrap_err().code(), "nothing_waits");
}

#[tokio::test]
async fn a_new_one_is_removed() {
    let hub = hub();
    add(&hub, copy("one", &about("a", "", &["a_x"], ""))).await.unwrap();
    hub.write(|tx| decline_plugin(tx, Caller::User, &id("acme.a"))).await.unwrap();
    assert_eq!(hub.read(plugins).await, []);
}
