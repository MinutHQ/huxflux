use crate::support::{hub, linked, some_rights};
use huxflux_access::{
    Writers, add_connection, authenticate_connection, bot_author, links, remove_link, rights,
};
use huxflux_policy::Caller;

#[tokio::test]
async fn the_keys_of_its_bots_end_with_it() {
    let hub = hub();
    let (link, bot, key) = linked(&hub, Writers::Me {}).await;
    let (other, _) =
        hub.write(|tx| add_connection(tx, Caller::User, "planner", some_rights())).await.unwrap();
    let refused = hub.write(move |tx| remove_link(tx, Some(Caller::Outside(bot)), link)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    hub.write(move |tx| remove_link(tx, Some(Caller::User), link)).await.unwrap();
    let read = hub.store.read(move |connection| {
        assert_eq!(authenticate_connection(connection, &key).unwrap_err().code(), "unknown_connection");
        assert_eq!(rights(connection, bot).unwrap_err().code(), "connection_removed");
        assert!(rights(connection, other).is_ok(), "others stay");
        assert_eq!(links(connection)?, []);
        bot_author(connection, bot)
    });
    assert_eq!(
        read.await.unwrap().system.as_deref(),
        Some("Northwind"),
        "its words still say whose they are"
    );
    let again = hub.write(move |tx| remove_link(tx, None, link)).await;
    assert_eq!(again.unwrap_err().code(), "link_not_found");
}
