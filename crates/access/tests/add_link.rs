use crate::support::{an_agent, hub, person};
use huxflux_access::{add_link, link, links};
use huxflux_policy::Caller;

#[tokio::test]
async fn only_the_user_links_a_system_and_its_names_are_harmless() {
    let hub = hub();
    let refused = hub.write(|tx| add_link(tx, an_agent(), "Northwind", person("me"))).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    let id = hub.write(|tx| add_link(tx, Caller::User, "Hux\u{200b}flux", person("me"))).await.unwrap();
    let found = hub.store.read(move |connection| Ok((link(connection, id)?, links(connection)?)));
    let (found, all) = found.await.unwrap();
    assert_eq!((found.system.as_str(), found.person.id.as_str()), ("Huxflux (bot)", "me"));
    assert_eq!(all, [found]);
}
