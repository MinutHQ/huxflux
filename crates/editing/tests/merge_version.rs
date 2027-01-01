use huxflux_editing::News;

use crate::support::{Desk, PLAN};

#[tokio::test]
async fn the_version_of_an_agent_comes_into_the_open_document() {
    let mut desk = Desk::new().await;
    let mut window = desk.joins("Laptop").await;
    window.types(6, " B");
    window.sends(&desk).await.unwrap();
    window.types(0, "#");
    desk.agent_says(1, &PLAN.replace("Monday", "Friday")).await.unwrap();
    window.hears_all().await;
    window.sends(&desk).await.unwrap();
    assert_eq!(window.shows(), "## Plan B\n\nWe start on Friday.\n\nThe end.\n");
    desk.later(60).await;
    assert_eq!(desk.versions().await, 3);
    assert_eq!(desk.text(3).await, window.shows());
    assert_eq!(window.hears().await, Some(News::Saved { version: 3 }));
}

#[tokio::test]
async fn an_agent_can_publish_although_people_edited_meanwhile() {
    let mut desk = Desk::new().await;
    let mut window = desk.joins("Laptop").await;
    for version in [2, 3] {
        window.types(6, "!");
        window.sends(&desk).await.unwrap();
        desk.later(60).await;
        assert_eq!(desk.versions().await, version);
    }
    let answer = desk.agent_says(1, &PLAN.replace("Monday", "Friday")).await.unwrap();
    assert!(answer.contains("version 4") && answer.contains("People edited it"), "{answer}");
    assert_eq!(desk.text(4).await, "# Plan!!\n\nWe start on Friday.\n\nThe end.\n");
    window.hears_all().await;
    assert_eq!(window.shows(), desk.text(4).await);
    // Now its own version is in between, so what it has is outdated.
    assert_eq!(desk.agent_says(2, "a").await, Err("artifact_changed".into()));
    let answer = desk.agent_says(4, "New\n").await.unwrap();
    assert!(!answer.contains("People"), "{answer}");
}

#[tokio::test]
async fn a_version_that_came_while_the_hub_was_off_is_merged_later() {
    let mut desk = Desk::new().await;
    let mut window = desk.joins("Laptop").await;
    window.types(6, " B");
    window.sends(&desk).await.unwrap();
    window.loses_connection();
    desk.restarts();
    desk.agent_says(1, &PLAN.replace("Monday", "Friday")).await.unwrap();
    let again = desk.joins("Phone").await;
    assert_eq!(
        (again.shows().as_str(), again.opened.version),
        ("# Plan B\n\nWe start on Friday.\n\nThe end.\n", 2)
    );
}

#[tokio::test]
async fn a_version_that_can_not_be_edited_ends_editing_and_loses_nothing() {
    let mut desk = Desk::new().await;
    let mut window = desk.joins("Laptop").await;
    window.types(0, "a");
    window.sends(&desk).await.unwrap();
    desk.agent_says(1, &"b".repeat(3 * 1024 * 1024)).await.unwrap();
    let heard = window.hears_all().await;
    assert!(
        matches!(heard.last(), Some(News::Closed { code, .. }) if code == "too_large_to_edit"),
        "{heard:?}"
    );
    desk.later(60).await;
    desk.agent_says(2, PLAN).await.unwrap();
    desk.later(60).await;
    assert!(desk.joins("Laptop").await.shows().contains('a'));
}
