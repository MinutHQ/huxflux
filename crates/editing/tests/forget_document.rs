use huxflux_artifacts::remove_artifact;
use huxflux_editing::News;

use crate::support::{Desk, User};

const DAY: u64 = 24 * 60 * 60;

#[tokio::test]
async fn somebody_who_was_away_for_days_can_still_merge() {
    let mut desk = Desk::new().await;
    let (mut one, mut two) = (desk.joins("Laptop").await, desk.joins("Phone").await);
    one.loses_connection();
    one.types(6, " B");
    two.types(0, "#");
    two.sends(&desk).await.unwrap();
    two.loses_connection();
    desk.later(6 * DAY).await;
    desk.later(6).await;
    assert!(one.comes_back(&desk).await);
    one.sends(&desk).await.unwrap();
    assert!(one.shows().starts_with("## Plan B\n"));
}

#[tokio::test]
async fn after_a_week_the_steps_are_forgotten() {
    let mut desk = Desk::new().await;
    let mut one = desk.joins("Laptop").await;
    one.types(0, "a");
    one.sends(&desk).await.unwrap();
    desk.later(8 * DAY).await;
    assert_eq!(desk.count("editing_documents").await, 1, "somebody is still there");
    one.loses_connection();
    desk.later(8 * DAY).await;
    for table in ["editing_documents", "editing_editors", "editing_changes"] {
        assert_eq!(desk.count(table).await, 0, "{table}");
    }
    let before = one.shows();
    assert!(!one.comes_back(&desk).await);
    assert_eq!(one.shows(), before);
}

#[tokio::test]
async fn nothing_is_left_of_an_artifact_that_is_gone() {
    let mut desk = Desk::new().await;
    let mut one = desk.joins("Laptop").await;
    one.types(0, "a");
    one.sends(&desk).await.unwrap();
    let id = desk.plan;
    desk.hub.write(move |tx| remove_artifact(tx, User, id)).await.unwrap();
    one.types(0, "a");
    assert_eq!(one.sends(&desk).await, Err("artifact_deleted"));
    desk.catch_up().await;
    let heard = one.hears_all().await;
    assert!(
        matches!(heard.last(), Some(News::Closed { code, .. }) if code == "artifact_not_found"),
        "{heard:?}"
    );
    assert_eq!(desk.count("editing_documents").await, 0);
    desk.later(60).await;
}
