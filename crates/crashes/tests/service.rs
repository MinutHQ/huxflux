use std::{sync::Arc, time::Duration};

use huxflux_crashes::{CrashesService, Here, crash, crashes};
use huxflux_kernel::{Error, Service};
use huxflux_plugins::PluginFailure;
use huxflux_protocol::{
    CrashPanic,
    CrashedPart::{Hub, Plugin},
};
use tokio::{
    sync::{Notify, broadcast},
    time::timeout,
};
use tokio_util::sync::CancellationToken;

use crate::support::{SECRET, World};

#[tokio::test]
async fn it_collects_what_was_saved_here_and_what_plugins_say() {
    let world = World::new();
    let blackbox = &world.here.blackbox;
    let before = world.report(Hub);
    blackbox.save(&before).unwrap();
    let (saved, failures) = (Arc::new(Notify::new()), broadcast::Sender::new(4));
    let service = CrashesService {
        store: world.hub.store.clone(),
        here: world.here.clone(),
        saved: Arc::clone(&saved),
        plugins: failures.subscribe(),
    };
    let stop = CancellationToken::new();
    let mut events = world.hub.store.subscribe();
    let running = tokio::spawn(Box::new(service).run(stop.clone()));
    let mut next = async || {
        let event = timeout(Duration::from_secs(5), events.recv()).await.unwrap().unwrap();
        event.topic.strip_prefix("crash:").unwrap().parse().unwrap()
    };
    assert_eq!(next().await, before.id);
    assert_eq!(blackbox.reports()[0].log, ["the last line with [removed]"], "the file too");

    let live = world.report(Hub);
    blackbox.save(&live).unwrap();
    saved.notify_one();
    assert_eq!(next().await, live.id);

    let problem =
        "It ended by itself (exit status: 3). It wrote:\none\nplanted words in /home/annalena".into();
    failures.send(PluginFailure { plugin: "acme.weather".parse().unwrap(), problem }).unwrap();
    let id = next().await;
    let report = world.hub.read(move |connection| crash(connection, id)).await.report;
    assert_eq!((report.part, report.plugin.as_deref()), (Plugin, Some("acme.weather")));
    assert_eq!(report.log, ["one", "[removed] in ~"]);
    assert!(report.ended.text.contains("exit status: 3"), "{}", report.ended.text);
    assert_eq!(world.hub.read(crashes).await.len(), 3);
    stop.cancel();
    running.await.unwrap().unwrap();
}

#[tokio::test]
async fn without_the_saved_secrets_a_report_has_nothing_that_could_contain_one() {
    let world = World::new();
    let mut before = world.report(Hub);
    before.panic = Some(CrashPanic { message: "planted words".into(), place: "a.rs:1".into() });
    world.here.blackbox.save(&before).unwrap();
    let failures = broadcast::Sender::new(4);
    let secrets = Arc::new(|_: &rusqlite::Connection| Err(Error::internal(anyhow::anyhow!("unreadable"))));
    let service = CrashesService {
        store: world.hub.store.clone(),
        here: Here { secrets, ..world.here.clone() },
        saved: Arc::default(),
        plugins: failures.subscribe(),
    };
    let stop = CancellationToken::new();
    let mut events = world.hub.store.subscribe();
    let running = tokio::spawn(Box::new(service).run(stop.clone()));
    let problem = "planted words\nplanted words".into();
    failures.send(PluginFailure { plugin: "acme.weather".parse().unwrap(), problem }).unwrap();
    for _ in 0..2 {
        let event = timeout(Duration::from_secs(5), events.recv()).await.unwrap().unwrap();
        let id = event.topic.strip_prefix("crash:").unwrap().parse().unwrap();
        let report = world.hub.read(move |connection| crash(connection, id)).await.report;
        assert!(!serde_json::to_string(&report).unwrap().contains(SECRET), "{report:?}");
    }
    stop.cancel();
    running.await.unwrap().unwrap();
}
