use crate::support::{User, World};
use huxflux_notifications::{Away, News, QuietHours, Topic, choose, set_quiet_hours};
use huxflux_policy::Scope;
use serde_json::{Value, json};

const KIND: Option<Topic> = Some(Topic::News(News::Away));

fn away(world: &World) -> Away {
    Away::new(world.hub.store.clone(), world.ways.clone(), "laptop".into())
}

#[tokio::test]
async fn a_relay_gets_it_only_if_the_user_wants_it_and_has_a_device() {
    let (world, wanted) = (World::new().await, [(None, false), (Some(true), true), (Some(false), false)]);
    world.run(|tx| choose(tx, User, Scope::Default, KIND, Some(true))).await;
    assert_eq!(away(&world).current().await.unwrap(), Value::Null, "there is no device");
    world.phone("one").await;
    for (choice, is_told) in wanted {
        world.run(move |tx| choose(tx, User, Scope::Default, KIND, choice)).await;
        let words = away(&world).current().await.unwrap();
        assert_eq!(words["messages"][0]["url"] == "one", is_told, "{choice:?}: {words}");
        if is_told {
            assert_eq!(words["messages"][0]["body"], "Can't reach Huxflux on laptop");
            assert_eq!(words["quiet"], json!([]));
        }
    }
    world.settle().await;
    assert_eq!(world.phones.heard("one").len(), 0, "the hub itself says nothing");
}

#[tokio::test]
async fn quiet_hours_go_along() {
    let world = World::new().await;
    world.phone("one").await;
    let (from, to) = ("13:00".parse().unwrap(), "14:00".parse().unwrap());
    let quiet = QuietHours { from, to, zone: "UTC".into() };
    world.run(move |tx| set_quiet_hours(tx, User, Some(&quiet))).await;
    world.run(|tx| choose(tx, User, Scope::Default, KIND, Some(true))).await;
    let words = away(&world).current().await.unwrap();
    let hour = 3_600_000;
    let start = world.clock.now().as_millisecond() + hour;
    assert_eq!(words["quiet"], json!([[start, start + hour]]));
    assert!(
        words["until_ms"].as_i64().unwrap() < world.clock.now().as_millisecond() + 12 * hour,
        "then it can't be sent"
    );
}

#[tokio::test]
async fn once_the_hub_is_back_every_device_takes_it_back() {
    let world = World::new().await;
    for name in ["one", "two"] {
        world.phone(name).await;
    }
    world.run(|tx| choose(tx, User, Scope::Default, KIND, Some(true))).await;
    let away = away(&world);
    let words = away.current().await.unwrap();
    away.told(words["mark"].as_str().unwrap()).await.unwrap();
    for name in ["one", "two"] {
        assert_eq!(world.phones.heard(name), ["(taken back)"]);
    }
    assert!(away.told("anything").await.is_err());
}
