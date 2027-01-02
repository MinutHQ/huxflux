use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use huxflux_kernel::hash_secret;
use huxflux_relay::{Limits, SignIn};
use huxflux_testkit::Browser;
use huxflux_tunnel::{ConnectedHub, Session, sign_in};
use serde_json::json;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;

use crate::support::{DEVICE, SOON, World, next};

const HUB: &str = "a token that is long enough to be one";
const OTHER: &str = "another token that is long enough";
const HOUR: Duration = Duration::from_hours(1);

async fn code<T>(result: impl Future<Output = huxflux_kernel::Result<T>>) -> String {
    result.await.err().map_or_else(|| "it worked".into(), |error| error.code().to_owned())
}

#[tokio::test]
async fn a_device_signs_in_with_a_browser_and_stays_signed_in() {
    let world = World::start().await;
    let started = world.start_sign_in().await;
    let mut browser = Browser::default();
    let page = browser.open(started.address.as_str()).await;
    assert!(page.text.contains(&started.code) && page.text.contains("laptop"), "{}", page.text);
    let done = browser.sign_in(started.address.as_str()).await;
    assert!(done.text.contains("alice@example.com") && done.status == 200, "{}", done.text);
    let signed_in = timeout(SOON, started.wait()).await.unwrap().unwrap();
    assert_eq!(signed_in.account, "alice@example.com");
    let session = Session::new(world.http.clone(), world.url.clone(), signed_in.refresh);
    assert_eq!(session.access().await.unwrap(), session.access().await.unwrap());
    assert_eq!(session.hubs().await.unwrap().len(), 0);
}

#[tokio::test]
async fn people_reach_only_their_own_hubs_and_cannot_tell_that_there_are_others() {
    let world = World::start().await;
    let alice = world.session("1", "alice@example.com").await;
    let bob = world.session("2", "bob@example.com").await;
    let (alices, bobs) = (alice.access().await.unwrap(), bob.access().await.unwrap());
    let mut hub = world.hub(HUB, Some(&alices)).await.unwrap();
    let about = json!({ "name": "home\n", "version": "1.2" });
    hub.send(Message::text(about.to_string())).await.unwrap();
    let address = hash_secret(HUB);
    let expected = ConnectedHub { hub: address.clone(), name: "home".into(), version: "1.2".into() };
    let listed = async {
        while alice.hubs().await.unwrap() != std::slice::from_ref(&expected) {
            tokio::task::yield_now().await;
        }
    };
    timeout(SOON, listed).await.unwrap();
    assert_eq!(bob.hubs().await.unwrap().len(), 0);

    let answer = async |hub: &str| {
        let request = world.http.get(world.at(&format!("v1/connect/{hub}"))).bearer_auth(&bobs);
        let request = request.header("connection", "Upgrade").header("upgrade", "websocket");
        let request = request.header("sec-websocket-version", "13").header("sec-websocket-key", "AAAA");
        let answer = request.send().await.unwrap();
        (answer.status(), answer.text().await.unwrap())
    };
    assert_eq!(answer(&address).await, answer(&hash_secret("nobody has this")).await);
    assert_eq!(code(world.app(&address, Some(&bobs))).await, "hub_offline");
    assert_eq!(code(world.app(&address, None)).await, "sign_in_required");
    assert_eq!(code(world.hub(HUB, None)).await, "sign_in_required");
    // The hub's own token says which hub it is, and not whose.
    assert_eq!(code(world.hub(HUB, Some(HUB))).await, "sign_in_required");
    world.app(&address, Some(&alices)).await.unwrap();
    assert!(next(&mut hub).await.is_some());
}

#[tokio::test]
async fn only_named_people_with_a_verified_address_get_in_and_may_try_another_account() {
    let world = World::start().await;
    let started = world.start_sign_in().await;
    let mut browser = Browser::default();
    let person = |email: &str, verified| json!({ "sub": "3", "email": email, "email_verified": verified });
    for claims in [
        person("mallory@evil.example", json!(true)),
        person("mallory@example.com.evil.example", json!(true)),
        person("mallory@notexample.com", json!(true)),
        person("mallory@example.com@evil.example", json!(true)),
        person("alice@example.com", json!(false)),
        person("someone@other.example", json!(true)),
        json!({ "sub": "3", "email": "alice@example.com" }),
        json!({ "sub": "3", "email": "alice@example.com", "email_verified": true, "aud": "other" }),
        json!({ "sub": "3", "email": "alice@example.com", "email_verified": true, "iss": "https://x.example" }),
        json!({ "sub": "3", "email": "alice@example.com", "email_verified": true, "nonce": "other" }),
        json!({ "sub": "3", "email": "alice@example.com", "email_verified": true, "exp": 1 }),
    ] {
        world.provider.claims(claims.clone());
        assert_eq!(browser.sign_in(started.address.as_str()).await.status, 403, "{claims}");
    }
    world.provider.person("4", "guest@other.example");
    assert_eq!(browser.sign_in(started.address.as_str()).await.status, 200);
    assert_eq!(timeout(SOON, started.wait()).await.unwrap().unwrap().account, "guest@other.example");
}

#[tokio::test]
async fn a_code_or_a_state_from_elsewhere_signs_nobody_in() {
    let world = World::start().await;
    world.provider.keep_codes();
    let (mine, theirs) = (world.start_sign_in().await, world.start_sign_in().await);
    let (mut victim, mut attacker) = (Browser::default(), Browser::default());
    let stolen = attacker.go_to_provider(theirs.address.as_str()).await;
    assert_eq!(victim.open(&stolen).await.status, 403, "this browser never pressed the button");
    let back = victim.go_to_provider(mine.address.as_str()).await;
    let state = |address: &str| address.split("state=").nth(1).unwrap().to_owned();
    let before = world.provider.exchanges();
    assert_eq!(victim.open(&stolen).await.status, 403, "it brings another state");
    assert_eq!(world.provider.exchanges(), before, "nothing is asked for a wrong state");

    let mut victim = Browser::default();
    let own = victim.go_to_provider(mine.address.as_str()).await;
    let foreign_code = stolen.replace(&state(&stolen), &state(&own));
    assert_eq!(victim.open(&foreign_code).await.status, 403, "this code belongs to another verifier");
    assert_ne!(back, own);

    let mut victim = Browser::default();
    let back = victim.go_to_provider(mine.address.as_str()).await;
    let cookie = victim.cookie.clone();
    assert_eq!(victim.open(&back).await.status, 200);
    victim.cookie = cookie;
    assert_eq!(victim.open(&back).await.status, 403, "each sign-in works once");
    let before = world.provider.exchanges();
    for path in ["sign-in/callback", "sign-in/callback?state=&code=x", "sign-in/callback?code=x"] {
        assert_eq!(Browser::default().open(&world.at(path)).await.status, 403, "{path}");
    }
    assert_eq!(world.provider.exchanges(), before, "nothing is asked for a wrong state");
    timeout(SOON, mine.wait()).await.unwrap().unwrap();
}

#[tokio::test]
async fn another_page_cannot_press_the_button_and_nothing_leads_to_another_site() {
    let world = World::start().await;
    let started = world.start_sign_in().await;
    let address = started.address.as_str();
    for origin in ["https://evil.example", "null", ""] {
        let page = Browser::default().press(address, origin).await;
        assert_eq!((page.status, page.to), (403, None), "{origin}");
    }
    let own = world.url.origin().ascii_serialization();
    let extra = format!("{address}&redirect_uri=https%3A%2F%2Fevil.example&next=%2F%2Fevil.example");
    let to = Browser::default().press(&extra, &own).await.to.unwrap();
    assert!(to.starts_with(&world.provider.issuer) && !to.contains("evil"), "{to}");

    let evil = sign_in(&world.http, &world.url, "<script>alert(1)</script>\"&").await.unwrap();
    let page = Browser::default().open(evil.address.as_str()).await;
    assert!(page.text.contains("&lt;script&gt;") && !page.text.contains("<script"), "{}", page.text);
    for wrong in ["sign-in", "sign-in?request=x.y", "sign-in?request=%3Cscript%3E"] {
        let page = Browser::default().open(&world.at(wrong)).await;
        assert!(page.status == 403 && !page.text.contains("script"), "{wrong}");
    }
}

#[tokio::test]
async fn a_device_code_is_answered_once_and_is_of_no_other_use() {
    let world = World::start().await;
    let (_, started) = world.post("device", "device_name=x").await;
    let device = started["device_code"].as_str().unwrap();
    let ask = format!("{DEVICE}&device_code={device}");
    assert_eq!(world.post("token", &ask).await.1["error"], "authorization_pending");
    let address = started["verification_uri_complete"].as_str().unwrap();
    assert!(!address.contains(device), "whoever sees the address can't take the sign-in");
    Browser::default().sign_in(address).await;
    let (_, tokens) = world.post("token", &ask).await;
    let refresh = tokens["refresh_token"].as_str().unwrap();
    assert_eq!(world.post("token", &ask).await.1["error"], "authorization_pending");
    let access = tokens["access_token"].as_str().unwrap();
    for (wrong, expected) in [
        (format!("grant_type=refresh_token&refresh_token={access}"), "invalid_grant"),
        (format!("grant_type=refresh_token&refresh_token={device}"), "invalid_grant"),
        (format!("grant_type=password&refresh_token={refresh}"), "unsupported_grant_type"),
        (format!("{DEVICE}&device_code=x.y"), "expired_token"),
    ] {
        let (status, answer) = world.post("token", &wrong).await;
        assert_eq!((status, answer["error"].as_str().unwrap()), (400, expected), "{wrong}");
    }
    for wrong in [refresh, device, "x"] {
        assert_eq!(code(world.app("x", Some(wrong))).await, "sign_in_required");
    }
    let mut saved = Vec::new();
    for name in ["relay.db", "relay.db-wal"] {
        saved.extend(tokio::fs::read(world.folder.path().join(name)).await.unwrap_or_default());
    }
    let has = |text: &str| saved.windows(text.len()).any(|part| part == text.as_bytes());
    assert!(has("alice@example.com") && !has(refresh) && !has(access), "only its hash is saved");
}

#[tokio::test]
async fn tokens_end_in_time_and_a_connected_hub_stays_signed_in() {
    let world = World::start().await;
    let session = world.session("1", "alice@example.com").await;
    let old = session.access().await.unwrap();
    let started = world.start_sign_in().await;
    world.clock.advance(HOUR);
    assert_eq!(code(world.app("x", Some(&old))).await, "sign_in_required");
    assert_eq!(Browser::default().open(started.address.as_str()).await.status, 403);
    assert_eq!(timeout(SOON, started.wait()).await.unwrap().unwrap_err().code(), "sign_in_refused");
    assert_eq!(session.hubs().await.unwrap().len(), 0, "it gets a new one by itself");

    let idle = world.session("1", "alice@example.com").await;
    let _hub = world.hub(HUB, Some(&session.access().await.unwrap())).await.unwrap();
    for _ in 0..100 {
        world.clock.advance(HOUR * 24);
        world.relay.tidy().await.unwrap();
    }
    let fresh = Session::new(world.http.clone(), world.url.clone(), "x".into());
    assert_eq!(code(fresh.access()).await, "signed_out");
    assert_eq!(code(idle.hubs()).await, "signed_out", "nobody used it for a hundred days");
    assert_eq!(session.hubs().await.unwrap().len(), 1);
}

#[tokio::test]
async fn signing_out_ends_open_connections_at_once() {
    let world = World::start().await;
    let (hubs, apps) =
        (world.session("1", "alice@example.com").await, world.session("1", "alice@example.com").await);
    let connect = async || {
        let mut hub = world.hub(HUB, Some(&hubs.access().await.unwrap())).await.unwrap();
        let app = world.app(&hash_secret(HUB), Some(&apps.access().await.unwrap())).await.unwrap();
        let name = next(&mut hub).await.unwrap();
        let half = world.app(&format!("../accept/{name}"), None).await.unwrap();
        (hub, app, half)
    };
    let (mut hub, mut app, _half) = connect().await;
    let access = apps.access().await.unwrap();
    apps.end().await.unwrap();
    assert_eq!(next(&mut app).await, None);
    assert_eq!(code(world.app(&hash_secret(HUB), Some(&access))).await, "sign_in_required");
    assert_eq!(code(apps.hubs()).await, "signed_out");
    assert_eq!(hubs.hubs().await.unwrap().len(), 1, "the hub is another device");

    // Whoever hosts the relay does it with another program, while this one runs.
    let file = world.folder.path().join("relay.db");
    assert_eq!(SignIn::sign_out(&file, "Alice@Example.com").await.unwrap(), 1);
    world.relay.tidy().await.unwrap();
    assert_eq!(next(&mut hub).await, None);
    assert_eq!(code(hubs.hubs()).await, "signed_out");
}

#[tokio::test]
async fn a_restart_in_the_middle_loses_no_sign_in() {
    let mut world = World::start().await;
    let started = world.start_sign_in().await;
    let mut browser = Browser::default();
    let back = browser.go_to_provider(started.address.as_str()).await;
    world.restart("example.com").await;
    assert_eq!(browser.open(&back).await.status, 200);
    world.restart("example.com").await;
    let signed_in = timeout(SOON, started.wait()).await.unwrap().unwrap();
    let session = Session::new(world.http.clone(), world.url.clone(), signed_in.refresh);
    session.access().await.unwrap();
    world.restart("example.com").await;
    assert_eq!(session.hubs().await.unwrap().len(), 0);
    world.restart("other.example").await;
    assert_eq!(code(session.hubs()).await, "signed_out", "the list of people has changed");
}

#[tokio::test]
async fn a_provider_that_fails_or_lies_lets_nobody_in() {
    let world = World::start().await;
    world.provider.set_broken(true);
    let started = world.start_sign_in().await;
    let origin = world.url.origin().ascii_serialization();
    let page = Browser::default().press(started.address.as_str(), &origin).await;
    assert_eq!((page.status, page.to), (502, None));
    world.provider.set_broken(false);
    assert_eq!(Browser::default().sign_in(started.address.as_str()).await.status, 200);
}

#[tokio::test]
async fn many_started_sign_ins_stop_nobody_and_one_person_cannot_fill_the_relay() {
    let world = World::with(Limits { hubs_each: 2, ..Limits::default() }).await;
    for _ in 0..3_000 {
        assert_eq!(world.post("device", "device_name=flood").await.0, 200);
    }
    let size = tokio::fs::metadata(world.folder.path().join("relay.db")).await.unwrap().len();
    assert!(size < 100_000, "starting saves nothing, and it has {size} bytes");
    let access = world.session("1", "alice@example.com").await.access().await.unwrap();
    let _one = world.hub(HUB, Some(&access)).await.unwrap();
    let _two = world.hub("another token that is long enough", Some(&access)).await.unwrap();
    assert!(world.hub("a third token that is long enough", Some(&access)).await.is_err());
    let bob = world.session("2", "bob@example.com").await.access().await.unwrap();
    world.hub("a third token that is long enough", Some(&bob)).await.unwrap();
}

#[tokio::test]
async fn a_machine_with_a_pass_reaches_only_the_hub_that_gave_it_and_only_until_it_is_taken_back() {
    let world = World::start().await;
    let access = world.session("1", "alice@example.com").await.access().await.unwrap();
    let (mut hub, _other) =
        (world.hub(HUB, Some(&access)).await.unwrap(), world.hub(OTHER, Some(&access)).await.unwrap());
    let (address, pass) = (hash_secret(HUB), "the pass of one machine");
    let say = |passes: &[&str]| {
        let hashes: Vec<_> = passes.iter().map(|pass| hash_secret(pass)).collect();
        Message::text(json!({ "name": "home", "passes": hashes }).to_string())
    };
    assert_eq!(code(world.app(&address, Some(pass))).await, "sign_in_required");
    hub.send(say(&[pass, "another"])).await.unwrap();
    let connected = async {
        loop {
            if let Ok(machine) = world.app(&address, Some(pass)).await {
                return machine;
            }
            tokio::task::yield_now().await;
        }
    };
    let machine = timeout(SOON, connected).await.unwrap();
    let mut far = world.accept(&next(&mut hub).await.unwrap()).await;
    let mut near = machine;
    near.send(Message::binary("hello")).await.unwrap();
    let heard = async {
        loop {
            // The relay's first ping can come before.
            match far.next().await.unwrap().unwrap() {
                Message::Ping(_) => {}
                other => return other,
            }
        }
    };
    assert_eq!(timeout(SOON, heard).await.unwrap(), Message::binary("hello"));

    // It isn't the person: not at their other hub, not in their list, and not as a hub.
    assert_eq!(code(world.app(&hash_secret(OTHER), Some(pass))).await, "sign_in_required");
    let list = world.http.get(world.at("v1/hubs")).bearer_auth(pass).send().await.unwrap();
    assert_eq!(list.status(), 401);
    assert_eq!(code(world.hub("a third token that is long enough", Some(pass))).await, "sign_in_required");
    assert_eq!(code(world.app(&address, Some(&hash_secret(pass)))).await, "sign_in_required");

    // The hub connects again and hasn't said anything yet.
    let mut hub = world.hub(HUB, Some(&access)).await.unwrap();
    world.app(&address, Some(pass)).await.unwrap();
    hub.send(say(&["another"])).await.unwrap();
    assert!(next(&mut near).await.is_none(), "its connection ends too");
    assert_eq!(code(world.app(&address, Some(pass))).await, "sign_in_required");
}
