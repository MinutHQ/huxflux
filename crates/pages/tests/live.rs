//! What the user sees and does in the browser of an agent.

use std::time::Duration;

use huxflux_pages::Part;
use huxflux_protocol::{Control, Screen, ScreenInput, ScreenState, UseScreen, WatchScreen};
use serde_json::{Value, json};
use tokio::time::{Instant, timeout};

use crate::support::{SOON, Site, World};

const PAGE: &str = r#"<!doctype html><title>Sign in</title><body style="margin:0">
<style>input, button, div { position: absolute; left: 0; width: 200px; height: 40px; box-sizing: border-box }</style>
<input id=name aria-label=Name style="top:0"><input id=secret aria-label=Secret type=password style="top:50px">
<button id=go style="top:100px" onclick="note('clicked')">Go</button>
<div id=pad style="top:150px;background:#abc"></div><p id=out style="position:absolute;top:200px"></p>
<script>
const note = text => out.textContent += text + ' ';
document.getElementById('secret').onkeydown = e => e.key == 'Enter' && note('length ' + e.target.value.length);
document.getElementById('name').oninput = e => note('[' + e.target.value + ']');
for (const kind of ['touchstart', 'touchmove', 'touchend']) pad.addEventListener(kind, e => note(kind + e.touches.length));
pad.onmousemove = e => e.buttons && note('drag');
pad.ondblclick = () => note('double');
addEventListener('wheel', e => note('wheel' + e.deltaY));
</script>"#;

const MOVING: &str = "<title>Moving</title><canvas id=c width=1200 height=600></canvas><script>
const x = c.getContext('2d'); setInterval(() => { for (let i = 0; i < 100; i++) {
x.fillStyle = `hsl(${Math.random() * 360} 80% 50%)`; x.fillRect(Math.random() * 1200, Math.random() * 600, 40, 40) } }, 30)</script>";

impl World {
    async fn watch(&self, after: Option<u64>) -> Screen {
        let asked = WatchScreen { place: self.place, after, wait_ms: 5000 };
        self.screens.watch(asked).await.unwrap()
    }

    /// The first that fits, while it watches as an app would.
    async fn watch_until(&self, fits: impl Fn(&Screen) -> bool) -> Screen {
        let looking = async {
            let mut seen = self.watch(None).await;
            while !fits(&seen) {
                seen = self.watch(Some(seen.number)).await;
            }
            seen
        };
        timeout(SOON, looking).await.unwrap()
    }

    async fn send(&self, inputs: Value) -> Result<(), &'static str> {
        let inputs: Vec<ScreenInput> = serde_json::from_value(inputs).unwrap();
        self.screens.send(UseScreen { place: self.place, inputs }).await.map_err(|error| error.code())
    }

    async fn click(&self, y: u32) {
        let at = json!({ "x": 100, "y": y });
        let with = |kind: &str| json!({ "type": kind, "x": at["x"], "y": at["y"] });
        self.send(json!([with("move"), with("press"), with("release")])).await.unwrap();
    }
}

async fn signing_in() -> (Site, World) {
    let site = Site::new(&[("/", PAGE), ("/moving", MOVING)]).await;
    let world = World::new().await;
    world.say(&format!("open localhost:{}", site.port)).await;
    (site, world)
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn the_user_watches_and_nothing_is_sent_without_a_change() {
    let site = Site::new(&[("/", PAGE), ("/moving", MOVING)]).await;
    let world = World::new().await;
    let before = world.watch(None).await;
    assert_eq!((before.state, before.reason.as_deref()), (ScreenState::Stopped, Some("Not yet.")));
    world.say(&format!("open localhost:{}", site.port)).await;
    let seen = world.watch_until(|seen| seen.picture.is_some()).await;
    let picture = seen.picture.unwrap();
    assert_eq!((seen.state, picture.media_type.as_str()), (ScreenState::Running, "image/jpeg"));
    assert_eq!(seen.address, Some(format!("http://localhost:{}/", site.port)));
    assert_eq!((seen.action.as_deref(), seen.control), (Some("open"), Control::Agent));

    world.say(&format!("type {} hunter2", world.number("Secret").await)).await;
    let action = world.watch(None).await.action.unwrap();
    assert!(action.starts_with("type e") && !action.contains("hunter2"), "{action}");

    world.say(&format!("open localhost:{}/moving", site.port)).await;
    let mut seen = world.watch_until(|seen| seen.address.as_ref().unwrap().ends_with("/moving")).await;
    let started = Instant::now();
    let mut pictures = 0_u32;
    while started.elapsed() < Duration::from_secs(1) {
        seen = world.watch(Some(seen.number)).await;
        pictures += u32::from(seen.picture.is_some());
    }
    assert!((2..=12).contains(&pictures), "{pictures} in a second");
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn the_user_signs_in_and_hands_back() {
    let (_site, world) = signing_in().await;
    let button = world.number("Go").await;
    assert_eq!(world.send(json!([{ "type": "text", "text": "early" }])).await, Err("not_in_control"));
    world.screens.take(world.place).unwrap();
    assert_eq!(world.watch(None).await.control, Control::You);

    world.click(20).await;
    world.send(json!([{ "type": "text", "text": "Zoë 👍🏽" }])).await.unwrap();
    let shift = json!({ "shift": true });
    let keys = json!([
        { "type": "key_down", "key": "X", "with": shift }, { "type": "key_up", "key": "X", "with": shift },
        { "type": "key_down", "key": "Backspace" }, { "type": "key_up", "key": "Backspace" },
        { "type": "key_down", "key": "Tab" }, { "type": "key_up", "key": "Tab" },
        { "type": "text", "text": "hunter2\n" },
    ]);
    world.send(keys).await.unwrap();
    world.click(120).await;
    world.screens.leave(world.place);

    let refused = world.parts(&format!("click {button}")).await.unwrap_err();
    assert!(refused.contains("The user had control") && refused.contains("not done"), "{refused}");
    let page = world.say("look").await;
    for expected in ["[Zoë 👍🏽X] [Zoë 👍🏽]", "length 7", "clicked"] {
        assert!(page.contains(expected), "{expected}: {page}");
    }
    // The browser itself shows it like this to anyone. A page can still do something else with it.
    assert!(!page.contains("hunter2"), "{page}");
    assert!(!world.say("errors").await.contains("hunter2"));
    world.say(&format!("click {button}")).await;
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn fingers_and_the_mouse_do_what_they_do_elsewhere() {
    let (_site, world) = signing_in().await;
    world.screens.take(world.place).unwrap();
    let click = |clicks: u8, kind: &str| json!({ "type": kind, "x": 100, "y": 170, "clicks": clicks });
    let inputs = json!([
        { "type": "touch", "phase": "start", "fingers": [{ "x": 50, "y": 170 }, { "x": 90, "y": 170 }] },
        { "type": "touch", "phase": "move", "fingers": [{ "x": 40, "y": 170 }, { "x": 120, "y": 170 }] },
        { "type": "touch", "phase": "end", "fingers": [] },
        { "type": "move", "x": 100, "y": 170 },
        click(1, "press"), { "type": "move", "x": 120, "y": 175, "held": "left" }, click(1, "release"),
        click(1, "press"), click(1, "release"), click(2, "press"), click(2, "release"),
        { "type": "scroll", "x": 100, "y": 170, "right": 0, "down": 120 },
    ]);
    world.send(inputs).await.unwrap();
    world.screens.leave(world.place);
    let parts = world.parts("wait wheel120").await;
    assert!(parts.unwrap_err().contains("The user had control"));
    world.say("wait wheel120").await;
    let page = world.say("look").await;
    for expected in ["touchstart2", "touchmove2", "touchend0", "drag", "double"] {
        assert!(page.contains(expected), "{expected}: {page}");
    }
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn the_agent_hears_once_that_the_user_was_there_and_the_user_why_it_ended() {
    let (_site, world) = signing_in().await;
    world.watch_until(|seen| seen.picture.is_some()).await;
    world.screens.take(world.place).unwrap();
    world.screens.leave(world.place);
    let parts = world.parts("look").await.unwrap();
    let [Part::Text(note), Part::Text(page)] = parts.as_slice() else { panic!("{parts:?}") };
    assert!(note.contains("You have it again") && page.contains("Secret"), "{note} {page}");
    assert_eq!(world.parts("look").await.unwrap().len(), 1);

    let World { pages, screens, place, .. } = world;
    let watch = |after| screens.watch(WatchScreen { place, after, wait_ms: 5000 });
    let seen = watch(None).await.unwrap();
    assert_eq!(seen.state, ScreenState::Running);
    let ((), ended) = tokio::join!(async { drop(pages) }, watch(Some(seen.number)));
    assert_eq!(ended.unwrap().state, ScreenState::Stopped);
    assert_eq!(screens.take(place).unwrap_err().code(), "screen_not_ready");
}
