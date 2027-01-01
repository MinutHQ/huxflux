use crate::support::{a_bot, hub, linked, person, some_rights};
use huxflux_access::{
    Writers, add_bot, add_connection, authenticate_connection, bot_author, bots_of, writer,
};
use huxflux_kernel::LinkId;
use huxflux_policy::Caller;

#[tokio::test]
async fn a_bot_has_its_own_key_and_shows_its_system() {
    let hub = hub();
    let (link, bot, key) = linked(&hub, Writers::Me {}).await;
    let found = hub.store.read(move |connection| {
        assert_eq!(bots_of(connection, link)?, [(bot, "one".to_owned())]);
        Ok((authenticate_connection(connection, &key)?, bot_author(connection, bot)?))
    });
    let (outside, author) = found.await.unwrap();
    assert_eq!((outside.id, outside.bot.unwrap().system.as_str()), (bot, "Northwind"));
    assert_eq!((author.name.as_str(), author.system.as_deref()), ("Helper", Some("Northwind")));

    for (to, caller, expected) in [
        (link, Caller::User, "bot_exists"),
        (link, Caller::Outside(bot), "user_only"),
        (LinkId::generate(), Caller::User, "link_not_found"),
    ] {
        let again = a_bot("one", Writers::Me {});
        let refused = hub.write(move |tx| add_bot(tx, caller, to, again, some_rights())).await;
        assert_eq!(refused.unwrap_err().code(), expected);
    }
}

#[tokio::test]
async fn a_key_without_a_link_speaks_for_nobody() {
    let hub = hub();
    let add = hub.write(|tx| add_connection(tx, Caller::User, "you", some_rights()));
    let (id, _) = add.await.unwrap();
    let found = hub.store.read(move |connection| {
        Ok((writer(connection, id, Some(person("me")))?, bot_author(connection, id)?))
    });
    let (guest, author) = found.await.unwrap();
    assert_eq!((guest, author.system), (None, None));
    assert_eq!(author.name, "you (bot)");
}
