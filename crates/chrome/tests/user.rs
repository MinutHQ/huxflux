//! What the user sees in Chrome, and how they stop a worker or take over.

use std::time::Duration;

use tokio::time::{sleep, timeout};

use crate::support::{Site, User, Worker};

const PAGE: &str = "<title>Page</title><button onclick=\"this.textContent = 'Pressed'\">Press</button>";

#[tokio::test]
#[ignore = "needs Chromium"]
async fn the_user_takes_over_and_hands_back() {
    let site = Site::new(&[("/", PAGE), ("/mail", "my mail")]).await;
    let (mut user, good) = (User::connected().await, site.at("good"));
    let worker = Worker::new(&user.chrome, std::slice::from_ref(&good));
    worker.says(&["open", &good]).await;
    user.reads("<b>Ada</b> uses a tab.").await;
    let number = worker.number("Press").await;

    user.clicks("Take over").await;
    for words in [&["look"] as &[_], &["screenshot"], &["click", &number], &["open", &good]] {
        assert!(worker.says(words).await.contains("The user is using this tab now"), "{words:?}");
    }
    // Nothing holds up where the user goes.
    let tab = user.finds(&format!("{good}/")).await;
    user.runs(&tab, &format!("location.href = '{}/mail'", site.at("evil"))).await;
    sleep(Duration::from_millis(300)).await;
    assert_eq!(site.heard("evil"), ["/mail"]);

    user.clicks("Hand back").await;
    let refused = worker.says(&["click", &number]).await;
    assert!(refused.contains("This was not done"), "{refused}");
    let refused = worker.says(&["look"]).await;
    assert!(refused.contains("where you may not be") && !refused.contains("my mail"), "{refused}");
    worker.says(&["open", &good]).await;
    worker.clicks("Press").await;
    assert!(worker.says(&["look"]).await.contains("Pressed"));
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn the_user_stops_a_worker_at_once_and_the_tab_stays() {
    let site = Site::new(&[("/", PAGE)]).await;
    let (mut user, good) = (User::connected().await, site.at("good"));
    let worker = Worker::new(&user.chrome, std::slice::from_ref(&good));
    worker.says(&["open", &good]).await;
    let waiting = async {
        let waited = timeout(Duration::from_secs(4), worker.says(&["wait", "never"])).await;
        waited.expect("it ends at once, and not after its time")
    };
    let (waited, ()) = tokio::join!(waiting, async {
        sleep(Duration::from_millis(300)).await;
        user.clicks("Stop").await;
    });
    assert!(waited.contains("stopped you"), "{waited}");
    for words in [&["look"] as &[_], &["open", &good]] {
        assert!(worker.says(words).await.contains("stopped you"), "{words:?}");
    }
    user.reads("is stopped.").await;
    assert!(user.tabs().await.contains(&format!("{good}/")));

    user.clicks("Allow again").await;
    assert!(worker.says(&["open", &good]).await.contains("Page"));
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn a_tab_that_the_user_has_stays_when_the_worker_ends() {
    let site = Site::new(&[("/", PAGE)]).await;
    let (mut user, good) = (User::connected().await, site.at("good"));
    let worker = Worker::new(&user.chrome, std::slice::from_ref(&good));
    worker.says(&["open", &good]).await;
    user.clicks("Take over").await;
    drop(worker);
    sleep(Duration::from_millis(500)).await;
    assert!(user.tabs().await.contains(&format!("{good}/")));
}
