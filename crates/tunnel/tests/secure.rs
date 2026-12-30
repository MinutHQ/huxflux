use std::sync::{Arc, Mutex};

use huxflux_tunnel::{Identity, PublicKey, accept, connect};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, duplex},
    join,
};

fn identity() -> Identity {
    Identity::new(&Identity::generate().unwrap()).unwrap()
}

/// Passes everything on after `change`, and keeps it.
async fn pass_on(
    mut from: impl AsyncRead + Unpin,
    mut to: impl AsyncWrite + Unpin,
    seen: Arc<Mutex<Vec<u8>>>,
    change: impl Fn(&mut [u8]),
) {
    let mut buffer = vec![0; 64 * 1024];
    while let Ok(count @ 1..) = from.read(&mut buffer).await {
        seen.lock().unwrap().extend(&buffer[..count]);
        change(&mut buffer[..count]);
        if to.write_all(&buffer[..count]).await.is_err() {
            return;
        }
    }
    to.shutdown().await.ok();
}

/// The app's end and the hub's end of a connection through a relay.
fn through(change: impl Fn(&mut [u8]) + Send + 'static) -> (DuplexStream, DuplexStream, Arc<Mutex<Vec<u8>>>) {
    let ((app, left), (right, hub)) = (duplex(64 * 1024), duplex(64 * 1024));
    let seen = Arc::new(Mutex::default());
    let ((from_app, to_app), (from_hub, to_hub)) = (tokio::io::split(left), tokio::io::split(right));
    tokio::spawn(pass_on(from_app, to_hub, Arc::clone(&seen), change));
    tokio::spawn(pass_on(from_hub, to_app, Arc::clone(&seen), |_| {}));
    (app, hub, seen)
}

#[tokio::test]
async fn the_relay_sees_nothing_of_what_is_said_and_who_says_it() {
    let (phone, hub) = (identity(), identity());
    let (left, right, seen) = through(|_| {});
    let (at_app, at_hub) = join!(connect(left, &phone, hub.public()), accept(right, &hub));
    let (mut at_app, (mut at_hub, who)) = (at_app.unwrap(), at_hub.unwrap());
    assert_eq!(who, phone.public());
    at_app.write_all(b"a secret question").await.unwrap();
    at_app.shutdown().await.unwrap();
    let mut text = String::new();
    at_hub.read_to_string(&mut text).await.unwrap();
    assert_eq!(text, "a secret question");
    at_hub.write_all(b"a secret answer").await.unwrap();
    at_hub.shutdown().await.unwrap();
    text.clear();
    at_app.read_to_string(&mut text).await.unwrap();
    assert_eq!(text, "a secret answer");

    let seen = seen.lock().unwrap().clone();
    let raw = |key: PublicKey| {
        let text = key.to_string();
        base64::Engine::decode(&base64::prelude::BASE64_URL_SAFE_NO_PAD, text).unwrap()
    };
    for hidden in [b"secret".to_vec(), raw(phone.public()), raw(hub.public())] {
        assert!(!seen.windows(hidden.len()).any(|part| part == hidden));
    }
}

#[tokio::test]
async fn a_relay_that_pretends_to_be_the_hub_is_refused() {
    let (phone, hub, relay) = (identity(), identity(), identity());
    let (left, right) = duplex(64 * 1024);
    let (at_app, at_relay) = join!(connect(left, &phone, hub.public()), accept(right, &relay));
    assert_eq!(at_app.unwrap_err().code(), "not_secure");
    assert!(at_relay.is_err(), "it doesn't even learn who the app is");
}

#[tokio::test]
async fn what_is_changed_on_the_way_is_never_accepted() {
    let (phone, hub) = (identity(), identity());
    let (left, right, _) = through(|bytes| {
        // Only what the app says, not the handshake.
        if bytes.len() == 1022 {
            bytes[500] ^= 1;
        }
    });
    let (at_app, at_hub) = join!(connect(left, &phone, hub.public()), accept(right, &hub));
    let (mut at_app, (mut at_hub, _)) = (at_app.unwrap(), at_hub.unwrap());
    // Encryption adds 22 bytes.
    at_app.write_all(&[1; 1000]).await.unwrap();
    at_app.flush().await.unwrap();
    let mut buffer = [0; 1000];
    assert!(at_hub.read(&mut buffer).await.is_err());
    assert_eq!(buffer, [0; 1000]);
}

#[tokio::test]
async fn an_end_that_the_relay_made_up_is_noticed() {
    let (phone, hub) = (identity(), identity());
    let (left, right) = duplex(64 * 1024);
    let (at_app, at_hub) = join!(connect(left, &phone, hub.public()), accept(right, &hub));
    let (mut at_app, (mut at_hub, _)) = (at_app.unwrap(), at_hub.unwrap());
    at_app.write_all(b"delete only").await.unwrap();
    at_app.flush().await.unwrap();
    drop(at_app);
    let mut text = String::new();
    assert!(at_hub.read_to_string(&mut text).await.is_err());
}
