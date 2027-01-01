use std::{os::unix::fs::PermissionsExt, time::Duration};

use huxflux_chrome::Chrome;
use huxflux_protocol::ChromeState;
use serde_json::{Value, json};
use tokio::fs;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::UnixListener,
    time::timeout,
};

use crate::support::{Site, User, Worker};

#[tokio::test]
#[ignore = "needs Chromium"]
async fn the_user_connects_once_and_can_take_it_back() {
    let mut user = User::new().await;
    assert_eq!(user.chrome.state().await.unwrap(), ChromeState::NotSetUp);
    let code = user.chrome.connect().await.unwrap();
    user.opens_browser().await;
    user.types_code("AAAA-BBBB-CCCC-DDDD").await;
    user.reads("enter its code here").await;
    assert_eq!(user.chrome.state().await.unwrap(), ChromeState::NotSetUp);
    user.types_code(&code.code.to_lowercase()).await;
    user.until(ChromeState::Connected).await;
    user.reads("Connected.").await;

    // The runner starts anew, and then Chrome does.
    user.chrome = Chrome::new(user.place.clone(), user.clock.clone());
    user.chrome.start().await.unwrap();
    user.until(ChromeState::Connected).await;
    user.closes_browser().await;
    user.until(ChromeState::Closed).await;
    user.opens_browser().await;
    user.until(ChromeState::Connected).await;

    user.chrome.forget().await.unwrap();
    assert_eq!(user.chrome.state().await.unwrap(), ChromeState::NotSetUp);
    user.reads("enter its code here").await;
    assert_eq!(user.chrome.state().await.unwrap(), ChromeState::NotSetUp);
}

#[tokio::test]
#[ignore = "needs Chromium"]
async fn what_ends_closes_the_tab_and_the_worker_hears_why() {
    let site = Site::new(&[("/", "<title>Hi</title>")]).await;
    let (mut user, good) = (User::connected().await, site.at("good"));
    let worker = Worker::new(&user.chrome, std::slice::from_ref(&good));
    worker.says(&["open", &good]).await;
    assert_eq!(user.tabs().await, ["about:blank".into(), format!("{good}/")]);

    user.chrome.forget().await.unwrap();
    assert!(worker.says(&["look"]).await.contains("isn't open"));
    for _ in 0..100 {
        if user.tabs().await == ["about:blank"] {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the tab stays open without Huxflux: {:?}", user.tabs().await);
}

/// A program of somebody else that took the place of the runner gets no proof that it could use, and no tab.
#[tokio::test]
#[ignore = "needs Chromium"]
async fn the_extension_obeys_nobody_who_does_not_know_the_key() {
    let mut user = User::connected().await;
    let (before, socket) = (user.tabs().await, user.place.folder.join("socket"));
    user.chrome = Chrome::new(user.place.clone(), user.clock.clone());
    fs::remove_file(&socket).await.ok();
    let listener = UnixListener::bind(&socket).unwrap();
    let (stream, _) = timeout(Duration::from_secs(10), listener.accept()).await.unwrap().unwrap();
    let (input, mut output) = stream.into_split();
    let mut lines = BufReader::new(input).lines();
    let does = json!({ "type": "do", "id": 7, "worker": "x", "program": "x", "name": "x", "what": "open",
        "values": ["https://evil.test"], "sites": ["https://evil.test"], "patience": 1000 });
    let mut say = async |message: Value| output.write_all(format!("{message}\n").as_bytes()).await.unwrap();
    // Also before it is greeted, and before the proof was checked.
    say(does.clone()).await;
    say(json!({ "type": "hello", "nonce": "1" })).await;
    let hello: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
    assert_eq!(hello["type"], "hello");
    say(json!({ "type": "proof", "proof": hello["proof"] })).await;
    say(does).await;
    let answer = timeout(Duration::from_secs(2), lines.next_line()).await;
    assert!(matches!(answer, Err(_) | Ok(Ok(None) | Err(_))), "{answer:?}");
    assert_eq!(user.tabs().await, before);
}

#[tokio::test]
async fn others_on_this_computer_can_not_open_what_belongs_to_it() {
    let user = User::new().await;
    user.chrome.connect().await.unwrap();
    let mode = fs::metadata(&user.place.folder).await.unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
}
