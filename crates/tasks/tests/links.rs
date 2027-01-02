use huxflux_kernel::{LinkKind, TaskId};
use huxflux_tasks::{NewTask, TaskChange, change_task, create_task, undo_change};
use huxflux_testkit::Hub;

use crate::support::{Player, User, create, hub, load, run, titled};

const TICKET: &str = "https://acme.example/browse/WEB-1";

async fn link(hub: &Hub, id: TaskId) -> Option<(LinkKind, Option<String>)> {
    load(hub, id).await.task.link.map(|link| (link.kind, link.id))
}

#[tokio::test]
async fn a_task_knows_the_ticket_that_it_is_about() {
    let hub = hub();
    let ticket = Some((LinkKind::Jira, Some("WEB-1".into())));
    let found = create(&hub, NewTask { text: format!("See {TICKET}."), ..titled("Fix it") }).await;
    assert_eq!(link(&hub, found).await, ticket);
    let given = create(&hub, NewTask { link: Some(TICKET.into()), ..titled("Fix it") }).await;
    assert_eq!(link(&hub, given).await, ticket);
    let none = NewTask { link: Some(String::new()), text: TICKET.into(), ..titled("Fix it") };
    assert_eq!(link(&hub, create(&hub, none).await).await, None);
    let wrong = NewTask { link: Some("javascript:alert(1)".into()), ..titled("Fix it") };
    assert_eq!(run(&hub, move |tx| create_task(tx, User, wrong)).await, Err("invalid_link"));
}

#[tokio::test]
async fn a_link_can_be_changed_removed_and_put_back() {
    let hub = hub();
    let id = create(&hub, NewTask { link: Some(TICKET.into()), ..titled("a") }).await;
    let change = |link: &str| TaskChange { link: Some(link.into()), ..TaskChange::default() };
    let other = change("https://example.com/");
    run(&hub, move |tx| change_task(tx, User, id, other)).await.unwrap();
    assert_eq!(link(&hub, id).await, Some((LinkKind::Other, None)));
    let none = change("");
    run(&hub, move |tx| change_task(tx, User, id, none)).await.unwrap();
    assert_eq!(link(&hub, id).await, None);
    let edit = load(&hub, id).await.changes.pop().unwrap();
    run(&hub, move |tx| undo_change(tx, User, edit.id)).await.unwrap();
    assert_eq!(link(&hub, id).await, Some((LinkKind::Other, None)));
    let wrong = change("WEB-1");
    assert_eq!(run(&hub, move |tx| change_task(tx, User, id, wrong)).await, Err("invalid_link"));
}

#[tokio::test]
async fn the_worker_gets_the_link_once() {
    let hub = hub();
    for text in ["Do it".to_owned(), format!("Do {TICKET} now")] {
        let id = create(&hub, NewTask { link: Some(TICKET.into()), text, ..titled("Fix it") }).await;
        let heard = Player::hired(&hub, id).await.hear().await;
        assert!(heard.starts_with("Fix it\n\nDo"), "{heard}");
        assert_eq!(heard.matches(TICKET).count(), 1, "{heard}");
    }
}
