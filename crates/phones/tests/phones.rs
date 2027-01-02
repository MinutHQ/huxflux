use std::time::Duration;

use huxflux_notifications::Way;
use huxflux_phones::{Apps, Clock, Limits, Phones, Secret, Settings};
use serde_json::{Value, json};

use crate::support::{SECRET, World, hub, outcome, token};

#[tokio::test]
async fn an_address_is_the_same_each_time_and_another_one_for_another_hub() {
    let world = World::start().await;
    let iphone = world.iphone(1).await;
    let key = iphone.hub.public_key().unwrap();
    let register = async |number, key: &str| {
        let phone = json!({ "platform": "apple", "token": token(number).to_uppercase() });
        let answer: Value = world.register(phone, key).await.json().await.unwrap();
        answer["endpoint"].as_str().unwrap().to_owned()
    };
    assert_eq!(register(1, &key).await, iphone.endpoint);
    assert_ne!(register(2, &key).await, iphone.endpoint);
    assert_ne!(register(1, &hub().public_key().unwrap()).await, iphone.endpoint);
    assert!(!iphone.endpoint.contains("01010101"));
}

#[tokio::test]
async fn what_is_saved_gives_neither_tokens_nor_addresses_away() {
    let mut world = World::start().await;
    let (iphone, android) = (world.iphone(1).await, world.android().await);
    iphone.show().await.unwrap();
    android.show().await.unwrap();
    let saved = world.saved().await;
    let has = |text: &str| saved.windows(text.len()).any(|part| part == text.as_bytes());
    assert!(has("com.example.app"));
    let address = iphone.endpoint.rsplit('/').next().unwrap();
    for secret in [&token(1), "google-token-of-a-phone", address, "Which one?", SECRET] {
        assert!(!has(secret), "{secret}");
    }
    world.restart().await;
    let path = format!("{}/v1/push/{address}", world.url);
    let iphone = crate::support::Pair { endpoint: path, ..iphone };
    assert_eq!(outcome(iphone.show().await), "sent", "and it is enough to go on after a restart");
}

#[tokio::test]
async fn only_the_publishers_apps_and_real_tokens_are_accepted() {
    let world = World::start().await;
    let key = hub().public_key().unwrap();
    let apple = |token: &str| json!({ "platform": "apple", "token": token });
    let long = "a".repeat(2000);
    for (phone, key, code) in [
        (json!({ "platform": "apple", "token": token(1), "app": "com.other" }), key.as_str(), "unknown_app"),
        (json!({ "platform": "google", "token": token(1), "sandbox": true }), &key, "unknown_app"),
        (apple("../../3/device/x"), &key, "invalid_token"),
        (apple(&format!("{}/..", token(1))), &key, "invalid_token"),
        (json!({ "platform": "google", "token": long }), &key, "invalid_token"),
        (apple(&token(1)), "AAAA", "invalid_key"),
    ] {
        let answer = world.register(phone.clone(), key).await;
        assert_eq!(answer.status(), 400);
        assert_eq!(answer.json::<Value>().await.unwrap()["error"]["code"], code, "{phone}");
    }
}

#[tokio::test]
async fn a_phone_can_end_its_address() {
    let world = World::start().await;
    let iphone = world.iphone(1).await;
    let ended = world.http.delete(&iphone.endpoint).send().await.unwrap();
    assert_eq!(ended.status(), 204);
    assert_eq!(outcome(iphone.show().await), "gone");
    assert_eq!(world.apple.received().len(), 0);
}

#[tokio::test]
async fn unused_phones_are_forgotten_sooner_if_they_never_got_anything() {
    let world = World::start().await;
    let (used, never, opened) = (world.iphone(1).await, world.iphone(2).await, world.iphone(3).await);
    used.show().await.unwrap();
    opened.show().await.unwrap();
    let known_after = async |days: u64| {
        world.clock.advance(Duration::from_hours(24 * days));
        world.phones.tidy().await.unwrap();
        (world.knows(&used).await, world.knows(&never).await, world.knows(&opened).await)
    };
    assert_eq!(known_after(7).await, (true, true, true));
    assert_eq!(known_after(1).await, (true, false, true));
    let phone = json!({ "platform": "apple", "token": token(3) });
    world.register(phone, &opened.hub.public_key().unwrap()).await;
    assert_eq!(known_after(82).await, (true, false, true));
    assert_eq!(known_after(1).await, (false, false, true), "the app of the last one was opened again");
}

#[tokio::test]
async fn made_up_phones_cannot_take_the_place_of_real_ones() {
    let world = World::with(Limits { phones: 3, ..Limits::default() }).await;
    let real = world.iphone(1).await;
    real.show().await.unwrap();
    for number in 2..20 {
        world.iphone(number).await;
    }
    assert_eq!(outcome(real.show().await), "sent");
    // Each gets something at once, because any phone that hasn't may have to make room for the next.
    let second = world.iphone(18).await;
    second.show().await.unwrap();
    let third = world.iphone(19).await;
    third.show().await.unwrap();
    let key = hub().public_key().unwrap();
    let new = world.register(json!({ "platform": "apple", "token": token(20) }), &key).await;
    assert_eq!(new.status(), 429, "all places belong to real ones");
    assert!(world.knows(&real).await && world.knows(&second).await && world.knows(&third).await);
    // With an address that exists already, so only the number of requests is in the way.
    // Many more than are allowed at once, because some room comes back while a slow computer sends them.
    let key = real.hub.public_key().unwrap();
    let mut left = 1000;
    while world.register(json!({ "platform": "apple", "token": token(1) }), &key).await.status() != 429 {
        left -= 1;
        assert!(left > 0, "too many at once");
    }
}

#[tokio::test]
async fn when_it_is_full_the_oldest_makes_room_also_within_a_day() {
    let world = World::with(Limits { phones: 5, ..Limits::default() }).await;
    let mut phones = Vec::new();
    for number in 1..=9 {
        phones.push(world.iphone(number).await);
        world.clock.advance(Duration::from_secs(1));
    }
    let mut known = Vec::new();
    for phone in &phones {
        known.push(world.knows(phone).await);
    }
    assert_eq!(known, [false, false, false, false, true, true, true, true, true]);
}

#[tokio::test]
async fn a_wrong_secret_is_noticed_before_anything_is_lost() {
    let world = World::start().await;
    let open = async |secret: &str| {
        let settings = Settings {
            url: "https://push.example.com".parse().unwrap(),
            apps: Apps::read(&world.folder.path().join("apps.json")).await.unwrap(),
            secret: Secret::new(secret).unwrap(),
            file: world.folder.path().join("push.db"),
            limits: Limits::default(),
            clock: Clock::default(),
        };
        Phones::open(settings).await.err().map(|error| format!("{error:#}"))
    };
    assert_eq!(open(SECRET).await, None);
    let problem = open("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=").await.unwrap();
    assert!(problem.contains("another secret"), "{problem}");
}
