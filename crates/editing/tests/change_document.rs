use huxflux_editing::News;

use crate::support::Desk;

#[tokio::test]
async fn a_change_reaches_everybody_else() {
    let desk = Desk::new().await;
    let (mut one, mut two) = (desk.joins("Laptop").await, desk.joins("Phone").await);
    one.hears_all().await;
    one.types(0, "Hello ");
    one.sends(&desk).await.unwrap();
    assert!(matches!(two.hears().await, Some(News::People { .. })));
    assert!(matches!(two.hears().await, Some(News::Changed { .. })));
    assert_eq!(two.shows(), one.shows());
    assert!(one.hears_all().await.is_empty(), "nobody hears their own changes");
}

#[tokio::test]
async fn sending_the_same_again_changes_nothing() {
    let desk = Desk::new().await;
    let (mut one, mut two) = (desk.joins("Laptop").await, desk.joins("Phone").await);
    one.types(0, "a");
    let before = one.known.clone();
    one.sends(&desk).await.unwrap();
    // The answer was lost, and more was written.
    one.known = before;
    one.types(1, "b");
    one.sends(&desk).await.unwrap();
    two.hears_all().await;
    assert!(two.shows().starts_with("ab#"));
    assert_eq!(desk.count("editing_changes").await, 2);
    let seat = one.seat(&desk);
    let nothing = r#"{"schema_version":1,"start_version":{},"changes":[]}"#;
    desk.editing.change("Laptop", &one.person.visitor, seat, nothing.into()).await.unwrap();
}

#[tokio::test]
async fn a_broken_change_harms_nobody() {
    let desk = Desk::new().await;
    let (mut one, mut two) = (desk.joins("Laptop").await, desk.joins("Phone").await);
    one.types(3, "abc");
    let good = one.unsent();
    for wrong in [
        good.replace("\"insert\"", "\"other\""),
        good.replace("root-text", "root-page"),
        good.replace("\"pos\":3", "\"pos\":-3"),
        good.replace("\"pos\":3", "\"pos\":30000"),
        good.chars().take(good.len() / 2).collect(),
        "[".repeat(100_000),
        String::new(),
    ] {
        assert_ne!(wrong, good);
        let sent = desk.editing.change("Laptop", &one.person.visitor, one.seat(&desk), wrong.clone()).await;
        assert_eq!(sent.unwrap_err().code(), "broken_change", "{wrong:.300}");
    }
    two.types(0, "x");
    two.sends(&desk).await.unwrap();
    let late = desk.joins("Tablet").await;
    assert_eq!(late.shows(), two.shows());
    assert!(one.hears_all().await.iter().any(|news| matches!(news, News::Changed { .. })));
}

#[tokio::test]
async fn nobody_makes_it_too_large_or_sends_without_an_end() {
    let desk = Desk::new().await;
    let mut one = desk.joins("Laptop").await;
    one.types(0, &"a".repeat(2 * 1024 * 1024));
    assert_eq!(one.sends(&desk).await, Err("too_large_to_edit"));
    let mut two = desk.joins("Phone").await;
    assert_eq!(two.shows(), crate::support::PLAN);
    let mut sent = 0;
    let refused = loop {
        two.types(0, "a");
        match two.sends(&desk).await {
            Ok(()) => sent += 1,
            Err(code) => break code,
        }
    };
    assert!((110..=120).contains(&sent) && refused == "too_fast", "{sent} {refused}");
    desk.hub.store.clock.advance(std::time::Duration::from_secs(1));
    two.sends(&desk).await.unwrap();
    let cursor = desk.editing.point("Phone", two.seat(&desk), Some("a".repeat(1025)));
    assert_eq!(cursor.unwrap_err().code(), "too_large");
}
