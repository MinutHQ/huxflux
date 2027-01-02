//! What stays of a sandbox after it ended.

use std::path::PathBuf;

use serde_json::{Value, json};
use tokio::time::sleep;

use super::{Plugin, SOON, order, timeout};

/// Not one of those that the client tries again by itself.
const REFUSED: u32 = 9;

async fn work(plugin: &Plugin, at: usize) -> PathBuf {
    PathBuf::from(plugin.server.sandboxes().await[at]["home"].as_str().unwrap()).join("work")
}

fn new(id: &str, code: &str) -> Value {
    let mut order = order(id);
    order["code"] = code.into();
    order
}

/// The images that still exist.
async fn kept(plugin: &Plugin) -> Vec<String> {
    let state = plugin.server.state().await;
    let all = state["left"].as_object().unwrap().iter();
    all.filter(|(_, about)| about["isThere"] == true).map(|(image, _)| image.clone()).collect()
}

async fn ended(plugin: &Plugin, at: usize) {
    let gone = async {
        while plugin.server.sandboxes().await[at]["left"].is_null() {
            sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, gone).await.unwrap();
}

#[tokio::test]
#[ignore = "needs the plugin's packages"]
async fn files_come_back_and_only_the_newest_are_kept() {
    let mut plugin = Plugin::new().await;
    plugin.ask("start", new("one", "first")).await.unwrap();
    std::fs::write(work(&plugin, 0).await, "1").unwrap();
    plugin.ask("stop", json!({ "id": "one" })).await.unwrap();
    assert_eq!(kept(&plugin).await, ["im-0"]);

    // The programs are among the files, so they can be of an older version than the hub.
    let mut later = new("one", "second");
    later["version"] = "2".into();
    plugin.ask("start", later).await.unwrap();
    assert_eq!(std::fs::read_to_string(work(&plugin, 1).await).unwrap(), "1");
    let ran = work(&plugin, 1).await.with_file_name(".huxflux-run/ran");
    assert!(std::fs::read_to_string(ran).unwrap().ends_with("second set-outside []\n"));

    // They can hold a sign-in, so no other sandbox gets them.
    plugin.ask("start", new("two", "third")).await.unwrap();
    assert!(!work(&plugin, 2).await.exists());

    std::fs::write(work(&plugin, 1).await, "2").unwrap();
    for _ in 0..2 {
        plugin.ask("stop", json!({ "id": "one" })).await.unwrap();
        assert_eq!(kept(&plugin).await, ["im-1"]);
    }
    plugin.ask("start", new("one", "fourth")).await.unwrap();
    assert_eq!(std::fs::read_to_string(work(&plugin, 3).await).unwrap(), "2");
}

#[tokio::test]
#[ignore = "needs the plugin's packages"]
async fn one_that_ended_by_itself_loses_nothing() {
    let mut plugin = Plugin::new().await;
    plugin.ask("start", new("one", "first")).await.unwrap();
    std::fs::write(work(&plugin, 0).await, "1").unwrap();
    plugin.server.change(json!({ "ends": [0] })).await;
    ended(&plugin, 0).await;
    plugin.server.change(json!({ "slowFiles": 3 })).await;
    plugin.ask("start", new("one", "second")).await.unwrap();
    assert!(work(&plugin, 1).await.exists());
}

#[tokio::test]
#[ignore = "needs the plugin's packages"]
async fn lost_files_are_told_and_older_ones_are_used() {
    let mut plugin = Plugin::new().await;
    for (code, text) in [("first", "1"), ("second", "2")] {
        plugin.ask("start", new("one", code)).await.unwrap();
        let place = work(&plugin, usize::from(text == "2")).await;
        std::fs::write(place, text).unwrap();
        if text == "1" {
            plugin.ask("stop", json!({ "id": "one" })).await.unwrap();
        }
    }
    plugin.server.change(json!({ "loses": 1 })).await;
    let problem = plugin.ask("stop", json!({ "id": "one" })).await.unwrap_err();
    assert!(problem.starts_with("files_lost: Modal could not keep"), "{problem}");
    assert_eq!(kept(&plugin).await, ["im-0"], "the older ones aren't deleted");
    let problem = plugin.ask("start", new("one", "third")).await.unwrap_err();
    assert!(problem.starts_with("files_lost"), "{problem}");
    assert_eq!(plugin.ids().await, ["one"], "it runs all the same");
    assert_eq!(std::fs::read_to_string(work(&plugin, 2).await).unwrap(), "1");
}

#[tokio::test]
#[ignore = "needs the plugin's packages"]
async fn a_stop_that_was_interrupted_anywhere_goes_on() {
    let mut plugin = Plugin::new().await;
    for (round, (call, before)) in
        [("ImagePublish", 0), ("ImageDelete", 0), ("ImagePublish", 0), ("ImagePublish", 1)]
            .into_iter()
            .enumerate()
    {
        plugin.ask("start", new("one", &format!("code-{round}"))).await.unwrap();
        let fault = |kind: &str| json!({ "call": call, "kind": kind, "code": REFUSED });
        let faults: Vec<_> = (0..before).map(|_| fault("none")).chain([fault("refused")]).collect();
        plugin.server.change(json!({ "faults": faults })).await;
        let stopped = plugin.ask("stop", json!({ "id": "one" })).await;
        assert!(stopped.is_err(), "{call} {before}");
        plugin.server.change(json!({ "faults": [] })).await;
        assert!(!kept(&plugin).await.is_empty(), "never without any");
        plugin.ask("stop", json!({ "id": "one" })).await.unwrap();
        assert_eq!(kept(&plugin).await, [format!("im-{round}")]);
    }
}

#[tokio::test]
#[ignore = "needs the plugin's packages"]
async fn nothing_is_left_of_a_deleted_one() {
    let mut plugin = Plugin::new().await;
    plugin.ask("start", new("one", "first")).await.unwrap();
    plugin.ask("stop", json!({ "id": "one" })).await.unwrap();
    plugin.ask("start", new("one", "second")).await.unwrap();
    // In the middle of a stop, with both of them there.
    let faults = [("none", 0), ("refused", REFUSED)]
        .map(|(kind, code)| json!({ "call": "ImagePublish", "kind": kind, "code": code }));
    plugin.server.change(json!({ "faults": faults })).await;
    plugin.ask("stop", json!({ "id": "one" })).await.unwrap_err();
    assert_eq!(kept(&plugin).await, ["im-0", "im-1"]);
    plugin.server.fail("ImageDelete", "refused", REFUSED, 1).await;
    plugin.ask("remove", json!({ "id": "one" })).await.unwrap_err();
    plugin.ask("remove", json!({ "id": "one" })).await.unwrap();
    assert_eq!(kept(&plugin).await, [""; 0]);

    plugin.ask("start", new("two", "third")).await.unwrap();
    plugin.server.change(json!({ "loses": 1 })).await;
    plugin.ask("remove", json!({ "id": "two" })).await.unwrap();
    assert_eq!((plugin.ids().await, kept(&plugin).await), (vec![], vec![]));
}

#[tokio::test]
#[ignore = "needs the plugin's packages"]
async fn a_wrong_image_can_be_replaced() {
    let mut plugin = Plugin::new().await;
    plugin.server.image("empty_1", &[]);
    let mut first = new("one", "first");
    first["image"] = "empty:1".into();
    plugin.ask("start", first).await.unwrap_err();
    plugin.ask("start", new("one", "second")).await.unwrap();
}
