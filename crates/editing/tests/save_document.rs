use huxflux_editing::News;

use crate::support::{Desk, PLAN};

#[tokio::test]
async fn a_pause_makes_a_version_with_everyone_who_took_part() {
    let mut desk = Desk::with(&[("plan.md", PLAN.as_bytes()), ("a.png", b"a")]).await;
    let (mut one, mut two) = (desk.joins("Laptop").await, desk.joins("Phone").await);
    one.types(0, "a");
    one.sends(&desk).await.unwrap();
    desk.later(59).await;
    assert_eq!(desk.versions().await, 1);
    two.hears_all().await;
    two.types(0, "b");
    two.sends(&desk).await.unwrap();
    desk.later(59).await;
    assert_eq!(desk.versions().await, 1, "the pause begins again");
    desk.later(1).await;
    assert_eq!(desk.text(2).await, format!("ba{PLAN}"));
    let details = desk.details().await;
    let version = details.versions.last().unwrap();
    assert_eq!(version.made_by, None);
    // Both windows are of the only user that a hub has.
    assert_eq!(version.edited_by.len(), 1);
    assert!(version.edited_by[0].person.is_some());
    assert_eq!(one.hears_all().await.last(), Some(&News::Saved { version: 2 }));
    assert_eq!(desk.count("editing_changes").await, 0, "the steps are forgotten");
    desk.later(600).await;
    assert_eq!(desk.versions().await, 2, "nothing new");
}

#[tokio::test]
async fn it_is_saved_when_the_last_one_leaves() {
    let mut desk = Desk::new().await;
    let (mut one, mut two) = (desk.joins("Laptop").await, desk.joins("Phone").await);
    one.types(0, "a");
    one.sends(&desk).await.unwrap();
    one.loses_connection();
    desk.later(6).await;
    assert_eq!(desk.versions().await, 1);
    two.loses_connection();
    desk.later(4).await;
    assert!(one.comes_back(&desk).await);
    desk.later(6).await;
    assert_eq!(desk.versions().await, 1, "a lost connection for a moment");
    one.loses_connection();
    desk.later(5).await;
    assert_eq!(desk.versions().await, 2);
}

#[tokio::test]
async fn it_is_saved_although_the_hub_was_restarted() {
    let mut desk = Desk::new().await;
    let mut one = desk.joins("Laptop").await;
    one.types(0, "a");
    one.sends(&desk).await.unwrap();
    desk.restarts();
    desk.later(60).await;
    assert_eq!(desk.text(2).await, format!("a{PLAN}"));
}

#[tokio::test]
async fn people_who_never_pause_still_get_versions() {
    let mut desk = Desk::new().await;
    let mut one = desk.joins("Laptop").await;
    for _ in 0..21 {
        one.types(0, "a");
        one.sends(&desk).await.unwrap();
        desk.later(30).await;
    }
    assert_eq!(desk.versions().await, 2);
}

#[tokio::test]
async fn what_was_taken_back_makes_no_version() {
    let mut desk = Desk::new().await;
    let mut one = desk.joins("Laptop").await;
    one.types(0, "a");
    one.sends(&desk).await.unwrap();
    one.text().delete(0, 1).unwrap();
    one.doc.commit();
    one.sends(&desk).await.unwrap();
    desk.later(60).await;
    assert_eq!(desk.versions().await, 1);
}

#[tokio::test]
async fn the_agent_that_made_it_reads_what_people_wrote() {
    let mut desk = Desk::new().await;
    let mut one = desk.joins("Laptop").await;
    one.types(0, "a");
    one.sends(&desk).await.unwrap();
    desk.later(60).await;
    let (id, caller) = (desk.plan, desk.caller());
    let seen = desk.hub.read(move |connection| huxflux_artifacts::artifact(connection, caller, id)).await;
    assert_eq!(seen.artifact.version, 2);
}
