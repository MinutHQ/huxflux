use huxflux_kernel::Error;
use huxflux_remote::{OutsideState, outside, set_outside, use_relay};

use crate::support::{RELAY, User, agent, hub, new_remote};

fn code(result: Result<(), Error>) -> &'static str {
    result.err().unwrap().code()
}

#[tokio::test]
async fn it_is_off_until_the_user_turns_it_on_and_off_with_another_relay() {
    let (hub, remote) = (hub(), new_remote());
    let state = async || {
        let remote = remote.clone();
        hub.read(move |connection| outside(connection, &remote, 0)).await.state
    };
    assert_eq!(state().await, OutsideState::Off);
    assert_eq!(code(hub.write(|tx| set_outside(tx, User, true, None)).await), "no_relay");
    hub.write(|tx| use_relay(tx, User, Some(RELAY))).await.unwrap();
    assert_eq!(state().await, OutsideState::Off);
    assert_eq!(code(hub.write(|tx| set_outside(tx, agent(), true, None)).await), "user_only");
    hub.write(|tx| set_outside(tx, User, true, None)).await.unwrap();
    assert_eq!(state().await, OutsideState::Connecting);
    hub.write(|tx| use_relay(tx, User, Some(RELAY))).await.unwrap();
    assert_eq!(state().await, OutsideState::Connecting, "the same relay changes nothing");
    hub.write(|tx| use_relay(tx, User, Some("https://other.example"))).await.unwrap();
    assert_eq!(state().await, OutsideState::Off);
    hub.write(|tx| set_outside(tx, User, true, None)).await.unwrap();
    hub.write(|tx| set_outside(tx, User, false, None)).await.unwrap();
    assert_eq!(state().await, OutsideState::Off);
}

#[tokio::test]
async fn an_issuer_needs_a_protected_address() {
    let hub = hub();
    hub.write(|tx| use_relay(tx, User, Some(RELAY))).await.unwrap();
    for wrong in ["http://issuer.example/directory", "issuer", ""] {
        let refused = hub.write(move |tx| set_outside(tx, User, true, Some(wrong))).await;
        assert_eq!(code(refused), "invalid_issuer");
    }
    let right = "https://issuer.example/directory";
    hub.write(move |tx| set_outside(tx, User, true, Some(right))).await.unwrap();
}
