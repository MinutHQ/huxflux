use huxflux_access::{KeyContent, KeyReach, add_artifact_key, change_artifact_key, remove_artifact_key};
use huxflux_artifacts::Visitor;
use huxflux_commonartifacts::{Agent, Right};
use huxflux_editing::News;

use crate::support::{Desk, User};

#[tokio::test]
async fn everybody_sees_who_is_there_and_where() {
    let desk = Desk::new().await;
    let mut laptop = desk.joins("Laptop").await;
    assert_eq!(laptop.opened.people.len(), 0);
    let mut phone = desk.joins("Phone").await;
    assert_eq!(phone.opened.people.len(), 1);
    assert_eq!(phone.opened.people[0].device, "Laptop");
    assert!(phone.opened.people[0].by.person.is_some());
    laptop.hears_all().await;
    desk.editing.point("Phone", phone.seat(&desk), Some("here".into())).unwrap();
    let editor = phone.opened.editor.clone();
    assert_eq!(laptop.hears().await, Some(News::Cursor { editor, cursor: Some("here".into()) }));
    phone.loses_connection();
    assert_eq!(laptop.hears().await, Some(News::People { people: vec![] }));
    let late = desk.joins("Tablet").await;
    assert_eq!(late.opened.people.len(), 1);
}

#[tokio::test]
async fn nobody_can_act_as_somebody_else() {
    let desk = Desk::new().await;
    let laptop = desk.joins("Laptop").await;
    let mut phone = desk.joins("Phone").await;
    phone.types(0, "a");
    let own = phone.opened.editor.clone();
    phone.opened.editor.clone_from(&laptop.opened.editor);
    assert_eq!(phone.sends(&desk).await, Err("not_open"));
    let pointed = desk.editing.point("Phone", phone.seat(&desk), None);
    assert_eq!(pointed.unwrap_err().code(), "not_open");
    // Coming back in the name of another one gives a new name instead.
    phone.comes_back(&desk).await;
    assert_ne!(phone.opened.editor, laptop.opened.editor);
    assert_ne!(phone.opened.editor, own);
}

#[tokio::test]
async fn coming_back_replaces_the_connection_that_is_lost() {
    let desk = Desk::new().await;
    let mut laptop = desk.joins("Laptop").await;
    let mut lost = laptop.connection.take();
    let editor = laptop.opened.editor.clone();
    laptop.comes_back(&desk).await;
    assert_eq!(laptop.opened.editor, editor);
    laptop.connection = std::mem::replace(&mut lost, laptop.connection.take());
    let heard = laptop.hears_all().await;
    assert!(
        matches!(heard.last(), Some(News::Closed { code, again: false, .. }) if code == "replaced"),
        "{heard:?}"
    );
    laptop.connection = lost;
    laptop.types(0, "a");
    laptop.sends(&desk).await.unwrap();
}

#[tokio::test]
async fn whoever_loses_access_is_out_at_once() {
    let mut desk = Desk::new().await;
    let can = [Right::Read, Right::Write].into_iter().collect();
    let new = KeyContent { name: "Planner".into(), reach: KeyReach::Everything, can };
    let (key, _) = desk.hub.write(move |tx| add_artifact_key(tx, User, new)).await.unwrap();
    let visitor = Visitor { system: Some(key), ..Visitor::USER };
    let agent = Agent { name: "Report".into(), ..Agent::default() };
    let unasked = Visitor { agent: Some(agent), ..visitor.clone() };
    assert_eq!(desk.tries("Agent", unasked).await.err(), Some("artifact_not_found"));
    let mut own = desk.joins("Laptop").await;
    let mut other = desk.tries("Planner", visitor.clone()).await.unwrap();
    other.types(0, "a");
    other.sends(&desk).await.unwrap();
    desk.catch_up().await;
    other.hears_all().await;

    let only_read = KeyContent {
        name: "Planner".into(),
        reach: KeyReach::Everything,
        can: [Right::Read].into_iter().collect(),
    };
    desk.hub.write(move |tx| change_artifact_key(tx, User, key, only_read)).await.unwrap();
    other.types(0, "b");
    assert_eq!(other.sends(&desk).await, Err("not_allowed"), "before anybody was told");
    desk.catch_up().await;
    let heard = other.hears_all().await;
    assert!(matches!(heard.last(), Some(News::Closed { again: false, .. })), "{heard:?}");
    assert_eq!(desk.tries("Planner", visitor.clone()).await.err(), Some("not_allowed"));
    desk.hub.write(move |tx| remove_artifact_key(tx, User, key)).await.unwrap();
    desk.catch_up().await;
    assert!(desk.tries("Planner", visitor).await.is_err());
    own.hears_all().await;
    assert!(own.shows().starts_with("a#"), "what was written before stays");
}

#[tokio::test]
async fn there_is_a_limit_for_people() {
    let desk = Desk::new().await;
    let mut windows = Vec::new();
    for number in 0..50 {
        windows.push(desk.joins(&number.to_string()).await);
    }
    assert_eq!(desk.tries("one more", Visitor::USER).await.err(), Some("too_many_editors"));
    assert!(windows[0].comes_back(&desk).await);
}
