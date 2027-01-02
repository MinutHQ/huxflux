use crate::support::{URL, an_agent, hub, repository};
use huxflux_policy::Caller;
use huxflux_workspaces::{NewRepository, add_repository, add_repository_in, hide_repository, repositories};

#[tokio::test]
async fn the_user_adds_each_address_once() {
    let hub = hub();
    let refused = hub.write(|tx| add_repository(tx, an_agent(), "app", Some(URL))).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    let id = repository(&hub).await;
    let again = hub.write(|tx| add_repository(tx, Caller::User, "other name", Some(URL))).await;
    assert_eq!(again.unwrap_err().code(), "repository_exists");
    for _ in 0..2 {
        hub.write(|tx| add_repository(tx, Caller::User, "only a folder", None)).await.unwrap();
    }
    let saved = hub.read(repositories).await;
    assert_eq!(saved.len(), 3);
    assert_eq!(saved.first().map(|first| first.id), Some(id));
}

#[tokio::test]
async fn one_without_an_address_is_known_by_its_folder() {
    let hub = hub();
    let (machine, other) = (hub.pair().await, hub.pair().await);
    let add = async |url: Option<&'static str>, machine, folder: &'static str| {
        let new = NewRepository { name: "notes", url, folder: Some((machine, folder)), base: None };
        let added = hub.write(move |tx| add_repository_in(tx, Caller::User, new)).await;
        added.map(|added| added.id).map_err(|error| error.code())
    };
    let id = add(None, machine, "/home/me/notes").await.unwrap();
    assert_eq!(add(None, machine, "/home/me/notes/").await, Err("repository_exists"));
    assert_ne!(add(None, other, "/home/me/notes").await, Ok(id), "another computer");

    hub.write(move |tx| hide_repository(tx, Caller::User, id)).await.unwrap();
    assert_eq!(add(Some(URL), machine, "/home/me/notes").await, Ok(id));
    let back = hub.read(repositories).await.into_iter().find(|one| one.id == id).unwrap();
    assert_eq!(back.url.as_deref(), Some(URL), "it has an address by now");

    hub.write(move |tx| hide_repository(tx, Caller::User, id)).await.unwrap();
    let elsewhere = add(Some("https://example.com/else.git"), machine, "/home/me/notes").await;
    assert_ne!(elsewhere.unwrap(), id, "another repository is in that folder now");
}

#[tokio::test]
async fn it_has_its_base_from_the_start_and_keeps_it_when_it_comes_back() {
    let hub = hub();
    let add = async |base: Option<&'static str>| {
        let new = NewRepository { name: "app", url: Some(URL), base, folder: None };
        hub.write(move |tx| add_repository_in(tx, Caller::User, new)).await.map_err(|error| error.code())
    };
    assert_eq!(add(Some("--force")).await, Err("invalid_line"));
    assert_eq!(hub.read(repositories).await, [], "nothing is added then");

    let first = add(Some("develop")).await.unwrap();
    assert!(!first.came_back);
    for (base, expected) in [(None, "develop"), (Some("next"), "next")] {
        hub.write(move |tx| hide_repository(tx, Caller::User, first.id)).await.unwrap();
        let again = add(base).await.unwrap();
        assert_eq!((again.id, again.came_back), (first.id, true));
        assert_eq!(hub.read(repositories).await[0].base.as_deref(), Some(expected));
    }
}
