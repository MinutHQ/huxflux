use std::time::Duration;

use base64::{Engine, prelude::BASE64_STANDARD};
use huxflux_pages::Part;
use tokio::time::sleep;

use crate::support::{SOON, Site, World};

const PAGE: &str = r#"<!doctype html><title>Shop</title><h1>Orders</h1>
<label>Name <input id=name></label>
<label>Size <select id=size><option>Small<option>Large</select></label>
<button onclick="out.textContent = `Hello ${document.getElementById('name').value} ${size.value}`">Send</button>
<button onclick="setTimeout(() => out.textContent = 'At last', 300)">Late</button>
<button onclick="out.textContent = 'Sure: ' + confirm('Really?')">Ask</button>
<a href="/second" target="_blank">More</a> <a href="/second">Next</a> <p id=out></p>
<script>console.error('broken thing'); fetch('/missing'); setTimeout(() => { throw new Error('boom') })</script>"#;

async fn site() -> Site {
    Site::new(&[("/", PAGE), ("/second", "<title>Second</title><h1>Another page</h1>")]).await
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn an_agent_uses_a_page() {
    let (site, world) = (site().await, World::new().await);
    assert!(world.parts("look").await.unwrap_err().contains("hux browser open"));
    assert!(world.say(&format!("open localhost:{}", site.port)).await.contains("Shop"));

    let page = world.say("look").await;
    assert!(page.starts_with("(From the page") && page.contains("Orders"), "{page}");
    world.say(&format!("type {} \"Ada --x\"", world.number("Name").await)).await;
    world.say(&format!("choose {} Large", world.number("Size").await)).await;
    assert_eq!(world.say(&format!("click {}", world.number("Send").await)).await, "Done");
    let page = world.say("look").await;
    assert!(page.contains("Hello Ada --x Large"), "{page}");

    world.say(&format!("click {}", world.number("Late").await)).await;
    world.say("wait \"At last\"").await;

    let errors = world.say("errors").await;
    for expected in ["broken thing", "boom", "/missing"] {
        assert!(errors.contains(expected), "{expected}: {errors}");
    }
    let again = world.say("errors").await;
    assert!(!again.contains("boom") && !again.contains("/missing"), "{again}");
    assert!(world.parts("click e9999").await.unwrap_err().contains("e9999"));
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn dialogs_tabs_and_going_back() {
    let (site, world) = (site().await, World::new().await);
    world.say(&format!("open localhost:{}", site.port)).await;
    for (answer, expected) in [("accept", "Sure: true"), ("dismiss", "Sure: false")] {
        world.say(&format!("click {}", world.number("Ask").await)).await;
        world.say(answer).await;
        world.say(&format!("wait \"{expected}\"")).await;
    }
    world.say(&format!("click {}", world.number("More").await)).await;
    world.say("wait \"Another page\"").await;
    let tabs = world.say("tabs").await;
    assert!(tabs.contains("t1") && tabs.contains("t2"), "{tabs}");
    world.say("tab t1").await;
    world.say(&format!("click {}", world.number("Next").await)).await;
    world.say("wait \"Another page\"").await;
    world.say("back").await;
    world.say("wait Orders").await;
    world.say("reload").await;
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn a_screenshot_has_the_chosen_size() {
    let (site, world) = (site().await, World::new().await);
    world.say(&format!("open localhost:{}", site.port)).await;
    world.say("size phone").await;
    let parts = world.parts("screenshot").await.unwrap();
    let [Part::Picture(picture)] = parts.as_slice() else { panic!("{parts:?}") };
    let picture = BASE64_STANDARD.decode(picture).unwrap();
    let number = |at: usize| u32::from_be_bytes(picture[at..at + 4].try_into().unwrap());
    assert_eq!((&picture[1..4], number(16), number(20)), (b"PNG".as_slice(), 390, 844));
}

async fn is_filled(folder: &str) -> bool {
    tokio::fs::read_dir(folder).await.unwrap().next_entry().await.unwrap().is_some()
}

/// How many processes there are with this in their command line.
async fn running(what: &str) -> usize {
    let mut count = 0;
    let mut processes = tokio::fs::read_dir("/proc").await.unwrap();
    while let Some(process) = processes.next_entry().await.unwrap() {
        let command = tokio::fs::read(process.path().join("cmdline")).await.unwrap_or_default();
        count += usize::from(String::from_utf8_lossy(&command).contains(what));
    }
    count
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn it_is_closed_without_work_and_nothing_is_left() {
    let (site, world) = (site().await, World::with(Duration::from_millis(300), None).await);
    let own = world.home.path().join("scratch").display().to_string();
    let open = format!("open localhost:{}", site.port);
    world.say(&open).await;
    let gone = async {
        while running(&own).await > 0 || is_filled(&own).await {
            sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(SOON, gone).await.unwrap();
    assert!(world.parts("look").await.unwrap_err().contains("No page is open"));
    world.say(&open).await;
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn two_agents_share_nothing() {
    let page =
        "<p id=p></p><script>p.textContent = 'Before: ' + document.cookie; document.cookie = 'a=1'</script>";
    let site = Site::new(&[("/", page)]).await;
    let (one, other) = tokio::join!(World::new(), World::new());
    let open = format!("open localhost:{}", site.port);
    tokio::join!(one.say(&open), other.say(&open));
    one.say(&open).await;
    assert!(one.say("look").await.contains("a=1"));
    assert!(!other.say("look").await.contains("a=1"));
}
