use huxflux_kernel::ProjectId;
use huxflux_placement::{Asked, Placed};
use huxflux_policy::Caller::User;
use huxflux_tasks::{NewTask, RepositoryChoice, RepositoryOption, create_task};
use huxflux_workspaces::set_project_line;

use crate::support::{about, hub};

fn options(placed: &Placed) -> Vec<(huxflux_kernel::RepositoryId, Option<u8>)> {
    let Some(RepositoryChoice::Likely { options, .. } | RepositoryChoice::Ask { options }) = &placed.choice
    else {
        return Vec::new();
    };
    options.iter().map(|RepositoryOption { repository, percent }| (*repository, *percent)).collect()
}

#[tokio::test]
async fn without_repositories_none_is_needed_and_the_only_one_is_likely() {
    let hub = hub();
    assert_eq!(hub.place(about("Fix it")).await, Placed { repository: None, choice: None });
    let web = hub.repository("web").await;
    let placed = hub.place(about("Fix it")).await;
    assert_eq!((placed.repository, options(&placed)), (Some(web), vec![(web, None)]));
}

#[tokio::test]
async fn a_project_with_one_repository_needs_no_question() {
    let hub = hub();
    let (web, api) = (hub.repository("web").await, hub.repository("api").await);
    let project = ProjectId::generate();
    let asked = Asked { text: "Fix web".into(), project: Some(project), is_from_outside: false };
    assert_eq!(hub.place(asked.clone()).await.repository, Some(web), "it works nowhere yet");
    hub.inner.write(move |tx| set_project_line(tx, project, api, "goal")).await.unwrap();
    let placed = hub.place(asked).await;
    assert_eq!(placed.repository, Some(api));
    assert!(matches!(placed.choice, Some(RepositoryChoice::Known { .. })), "{placed:?}");
}

#[tokio::test]
async fn what_is_known_never_reaches_the_decider() {
    let hub = hub();
    let (web, _) = (hub.repository("web").await, hub.repository("api").await);
    hub.connect().await;
    let certain = hub.place(about("See https://example.com/acme/web/issues/1")).await;
    assert!(matches!(certain.choice, Some(RepositoryChoice::Known { .. })), "{certain:?}");
    let probable = hub.place(about("Fix the login in web")).await;
    assert_eq!((certain.repository, probable.repository), (Some(web), Some(web)));
    assert!(matches!(probable.choice, Some(RepositoryChoice::Likely { .. })), "{probable:?}");
    assert_eq!(hub.played.times(), 0);
}

#[tokio::test]
async fn the_decider_chooses_or_only_sorts() {
    let hub = hub();
    let (web, api) = (hub.repository("web").await, hub.repository("api").await);
    hub.connect().await;
    hub.played.says(&[("web", 0.03), ("api", 0.95), ("unsure", 0.02)]);
    let sure = hub.place(about("The database is slow")).await;
    assert_eq!((sure.repository, options(&sure)), (Some(api), vec![(api, Some(95)), (web, Some(3))]));
    assert!(matches!(sure.choice, Some(RepositoryChoice::Likely { .. })), "{sure:?}");

    hub.played.says(&[("web", 0.3), ("api", 0.6), ("unsure", 0.1)]);
    let unsure = hub.place(about("It is slow")).await;
    assert_eq!((unsure.repository, options(&unsure)), (None, vec![(api, Some(60)), (web, Some(30))]));
    let heard = hub.played.heard.lock().unwrap();
    assert_eq!(heard[0].options[0].description.as_deref(), Some("example.com/acme/api"));
}

#[tokio::test]
async fn without_a_decider_the_mentioned_and_the_most_used_come_first() {
    let hub = hub();
    let (web, api) = (hub.repository("web").await, hub.repository("api").await);
    let docs = hub.repository("docs").await;
    let task = NewTask { title: "x".into(), repository: Some(docs), ..NewTask::default() };
    hub.inner.write(move |tx| create_task(tx, User, task)).await.unwrap();
    let placed = hub.place(about("web and api disagree")).await;
    assert_eq!((placed.repository, options(&placed)), (None, vec![(api, None), (web, None), (docs, None)]));
    let placed = hub.place(about("Something is slow")).await;
    assert_eq!(options(&placed)[0], (docs, None));
}

#[tokio::test]
async fn an_address_that_strangers_wrote_is_only_a_hint() {
    let hub = hub();
    let (web, _) = (hub.repository("web").await, hub.repository("api").await);
    let asked = Asked { is_from_outside: true, ..about("See https://example.com/acme/web/issues/1") };
    let placed = hub.place(asked).await;
    assert_eq!(placed.repository, Some(web));
    assert!(matches!(placed.choice, Some(RepositoryChoice::Likely { .. })), "{placed:?}");
}
