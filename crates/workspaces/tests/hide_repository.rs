use crate::support::{URL, an_agent, hub, repository};
use huxflux_policy::Caller::User;
use huxflux_workspaces::{
    Repository, add_repository, change_repository, hide_repository, repositories, repository_in,
    set_repository_folder,
};

#[tokio::test]
async fn adding_it_again_brings_it_back_with_its_settings() {
    let hub = hub();
    let (machine, id) = (hub.pair().await, repository(&hub).await);
    hub.write(move |tx| set_repository_folder(tx, User, id, machine, "/home/me/app")).await.unwrap();
    hub.write(move |tx| change_repository(tx, User, id, "app", Some("develop"))).await.unwrap();
    let before = hub.read(repositories).await.remove(0);

    hub.write(move |tx| hide_repository(tx, User, id)).await.unwrap();
    assert_eq!(hub.read(repositories).await, []);
    assert_eq!(hub.read(move |connection| repository_in(connection, machine, "/home/me/app")).await, None);
    let again = hub.write(move |tx| hide_repository(tx, User, id)).await;
    assert_eq!(again.unwrap_err().code(), "repository_not_found");

    let back = hub.write(|tx| add_repository(tx, User, "shop", Some(URL))).await.unwrap();
    assert_eq!(back, id);
    assert_eq!(hub.read(repositories).await, [Repository { name: "shop".into(), ..before }]);
    let twice = hub.write(|tx| add_repository(tx, User, "shop", Some(URL))).await;
    assert_eq!(twice.unwrap_err().code(), "repository_exists");
    let events = hub.events_about(&format!("repository:{id}")).await;
    assert!(events.contains(&"repository.removed".to_owned()));
}

#[tokio::test]
async fn only_the_user_can() {
    let hub = hub();
    let id = repository(&hub).await;
    let refused = hub.write(move |tx| hide_repository(tx, an_agent(), id)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
}
