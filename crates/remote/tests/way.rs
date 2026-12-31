use std::sync::Arc;

use huxflux_access::Attempts;
use huxflux_kernel::{MachineId, Result};
use huxflux_remote::{Remote, relay, sign_in, use_relay, way_to_hub};
use huxflux_tunnel::{Identity, SignedIn, WayToHub};

use crate::support::{Hub, RELAY, User, hub};

async fn way(hub: &Hub, remote: &Remote, machine: MachineId) -> Result<WayToHub> {
    let remote = remote.clone();
    hub.read(move |connection| Ok(way_to_hub(connection, &remote, machine))).await
}

#[tokio::test]
async fn only_a_relay_with_a_sign_in_needs_a_pass_and_each_machine_gets_its_own() {
    let identity = Identity::new(&Identity::generate().unwrap()).unwrap();
    let (hub, remote) = (hub(), Remote::new(identity, Arc::new(Attempts::default())));
    let (one, two) = (MachineId::generate(), MachineId::generate());
    assert_eq!(way(&hub, &remote, one).await.unwrap_err().code(), "hub_out_of_reach");
    hub.write(|tx| use_relay(tx, User, Some(RELAY))).await.unwrap();
    assert_eq!(way(&hub, &remote, one).await.unwrap().pass, None);

    let chosen = hub.read(relay).await.unwrap();
    let signed_in = SignedIn { refresh: "refresh".into(), account: "alice@example.com".into() };
    hub.write(move |tx| sign_in(tx, User, &chosen, signed_in)).await.unwrap();
    let found = way(&hub, &remote, one).await.unwrap();
    let pass = found.pass.clone().unwrap();
    assert!(!pass.reveal().contains("refresh"));
    assert_eq!(way(&hub, &remote, one).await.unwrap(), found, "a runner that has it already goes on");
    assert_ne!(way(&hub, &remote, two).await.unwrap().pass, found.pass);

    hub.write(|tx| use_relay(tx, User, Some("https://other.example/"))).await.unwrap();
    assert_ne!(way(&hub, &remote, one).await.unwrap().pass, found.pass);
}
