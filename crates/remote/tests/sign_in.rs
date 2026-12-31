use huxflux_remote::{relay, sign_in, signed_out, use_relay};
use huxflux_tunnel::SignedIn;

use crate::support::{RELAY, User, agent, hub};

fn signed_in() -> SignedIn {
    SignedIn { refresh: "refresh".into(), account: "alice@example.com".into() }
}

#[tokio::test]
async fn a_sign_in_belongs_to_the_relay_for_which_it_started() {
    let hub = hub();
    hub.write(|tx| use_relay(tx, User, Some(RELAY))).await.unwrap();
    let first = hub.read(relay).await.unwrap();
    let at = first.clone();
    let refused = hub.write(move |tx| sign_in(tx, agent(), &at, signed_in())).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    let at = first.clone();
    assert!(hub.write(move |tx| sign_in(tx, User, &at, signed_in())).await.unwrap());
    assert_eq!(hub.read(relay).await.unwrap().hub(), first.hub(), "apps find the hub where it was");
    assert_eq!(hub.read(signed_out).await, None);

    hub.write(|tx| use_relay(tx, User, Some("https://other.example/"))).await.unwrap();
    let second = hub.read(relay).await;
    assert!(!hub.write(move |tx| sign_in(tx, User, &first, signed_in())).await.unwrap());
    assert!(hub.read(relay).await == second, "it changes nothing about the new one");
}
