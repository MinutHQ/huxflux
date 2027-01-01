use std::collections::BTreeSet;

use crate::support::{a_bot, hub, linked, some_rights};
use huxflux_access::{Writers, add_bot, authenticate_connection, bots_of, drop_unlisted};
use huxflux_policy::Caller;

#[tokio::test]
async fn only_what_its_system_still_lists_keeps_a_key() {
    let hub = hub();
    let (link, one, key) = linked(&hub, Writers::Me {}).await;
    let add =
        hub.write(move |tx| add_bot(tx, Caller::User, link, a_bot("two", Writers::Me {}), some_rights()));
    let (two, _) = add.await.unwrap();
    let drop = async |listed: &[&str]| {
        let listed: BTreeSet<_> = listed.iter().map(|code| (*code).to_owned()).collect();
        hub.write(move |tx| drop_unlisted(tx, link, &listed)).await.unwrap()
    };
    assert_eq!(drop(&["one", "two", "new"]).await, []);
    assert_eq!(drop(&["two"]).await, [one]);
    let read = hub.store.read(move |connection| {
        assert_eq!(authenticate_connection(connection, &key).unwrap_err().code(), "unknown_connection");
        bots_of(connection, link)
    });
    assert_eq!(read.await.unwrap(), [(two, "two".to_owned())]);
}
