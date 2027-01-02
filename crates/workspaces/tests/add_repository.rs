use crate::support::{URL, an_agent, hub, repository};
use huxflux_policy::Caller;
use huxflux_workspaces::{
    NewRepository, add_repository, add_repository_in, hide_repository, repositories, repository_like,
};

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

/// Every client could read it, and keeps a copy of the list.
#[tokio::test]
async fn a_password_in_an_address_is_refused_and_one_from_before_is_removed() {
    const CLEAN: [&str; 2] = [
        include_str!("../migrations/0015_no_passwords.sql"),
        include_str!("../migrations/0016_no_hidden_passwords.sql"),
    ];
    let hub = hub();
    let refused =
        hub.write(|tx| add_repository(tx, Caller::User, "app", Some("ssh://git:secret@example.com/a"))).await;
    assert_eq!(refused.unwrap_err().code(), "password_in_url");

    let addresses = [
        ("ssh://git:secret@example.com/a", Some("ssh://git@example.com/a")),
        ("ssh://git:sec@ret@example.com:22/a:b@c", Some("ssh://git@example.com:22/a:b@c")),
        ("ssh://git%3Asecret@example.com/b", Some("ssh://git@example.com/b")),
        ("ssh://:secret@example.com", Some("ssh://example.com")),
        ("ssh://git:secret@example.com/twice", None),
        ("ssh://git@example.com/twice", Some("ssh://git@example.com/twice")),
        ("ssh://example.com:22/a@b", Some("ssh://example.com:22/a@b")),
        ("git@example.com:a/b.git", Some("git@example.com:a/b.git")),
        (URL, Some(URL)),
        ("https://me:sec/ret@example.com/cut", Some("https://example.com/cut")),
        ("ssh://me@work:sec/r/et@example.com/cut", Some("ssh://example.com/cut")),
        ("me%3Asecret@example.com:a/b.git", Some("me@example.com:a/b.git")),
        ("git%3asecret@example.com:a/b.git", None),
        ("https://example.com:8443/@a/b", Some("https://example.com:8443/@a/b")),
        ("https://[fd00::1]/a@b", Some("https://[fd00::1]/a@b")),
    ];
    let found = hub.write(move |tx| {
        let connection = tx.connection();
        for (number, (url, _)) in addresses.iter().enumerate() {
            let sql = "INSERT INTO workspaces_repositories (id, name, url) VALUES (?1, 'a', ?2)";
            connection.execute(sql, [&format!("{number:02}"), *url])?;
            let sql = "INSERT INTO events (at_ms, topic, kind, data)
                       VALUES (1, 'repository:1', 'repository.added', json_object('url', ?1))";
            connection.execute(sql, [url])?;
        }
        CLEAN.iter().try_for_each(|clean| connection.execute_batch(clean))?;
        let sql = "SELECT url FROM workspaces_repositories ORDER BY id";
        let saved: Vec<Option<String>> =
            connection.prepare(sql)?.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?;
        let sql = "SELECT count(*) FROM events WHERE data LIKE '%sec%r%et%'";
        let events: u32 = connection.query_row(sql, [], |row| row.get(0))?;
        let sql = "SELECT count(*) FROM events WHERE data LIKE ?1";
        let others: u32 = connection.query_row(sql, [format!("%{URL}%")], |row| row.get(0))?;
        Ok((saved, events, others))
    });
    let (saved, events, others) = found.await.unwrap();
    let expected: Vec<_> = addresses.iter().map(|(_, url)| url.map(ToOwned::to_owned)).collect();
    assert_eq!((saved, events, others), (expected, 0, 1));
}

#[tokio::test]
async fn a_clone_is_recognised_by_its_folder_or_any_form_of_its_address() {
    let hub = hub();
    let (machine, other) = (hub.pair().await, hub.pair().await);
    let add = async |url: Option<&'static str>, folder: Option<&'static str>| {
        let new =
            NewRepository { name: "app", url, folder: folder.map(|folder| (machine, folder)), base: None };
        hub.write(move |tx| add_repository_in(tx, Caller::User, new)).await.unwrap().id
    };
    let app = add(Some("https://example.com/me/app.git"), None).await;
    let notes = add(None, Some("/home/me/notes")).await;
    let like = async |url: Option<&'static str>, machine, folder: &'static str| {
        hub.read(move |connection| repository_like(connection, url, (machine, folder))).await
    };
    assert_eq!(like(Some("git@example.com:me/app"), other, "/anywhere").await, Some(app));
    assert_eq!(like(Some("git@example.com:me/else"), machine, "/home/me/notes").await, Some(notes));
    assert_eq!(like(None, other, "/home/me/notes").await, None, "another computer");
    assert_eq!(like(Some("/home/me/app"), machine, "/home/me/app").await, None);
    hub.write(move |tx| hide_repository(tx, Caller::User, app)).await.unwrap();
    assert_eq!(like(Some("https://example.com/me/app"), machine, "/x").await, None, "it was removed");
}
