use super::*;

const TOKEN: &str = "a token that is long enough to be one";

fn relay(connections: usize) -> Relay {
    Relay::new(Limits { hubs: 1, connections, ..Limits::default() })
}

#[test]
fn a_hub_that_connects_again_replaces_itself_and_only_itself() {
    let relay = relay(1);
    let address = hash_secret(TOKEN);
    let mut first = relay.register(TOKEN, None).unwrap();
    let waiting = relay.wait_for(&address, None).unwrap();
    assert!(first.news.try_recv().is_ok());
    let mut second = relay.register(TOKEN, None).unwrap();
    assert!(first.ended.is_cancelled() && !second.ended.is_cancelled());
    drop(first);
    assert_eq!(relay.wait_for(&address, None).err().unwrap().code(), "too_many_connections");
    drop(waiting);
    let _waiting = relay.wait_for(&address, None).unwrap();
    assert!(second.news.try_recv().is_ok());
    let other = relay.register("another token that is long enough", None);
    assert_eq!(other.err().unwrap().code(), "relay_full");
    drop(second);
    assert_eq!(relay.wait_for(&address, None).err().unwrap().code(), "hub_offline");
}

#[test]
fn a_connection_can_be_taken_once_and_only_while_the_app_waits() {
    let relay = relay(10);
    let mut hub = relay.register(TOKEN, None).unwrap();
    let waiting = relay.wait_for(&hub.address, None).unwrap();
    let name = hub.news.try_recv().unwrap();
    assert!(relay.take(&name).is_ok() && relay.take(&name).is_err());
    drop(waiting);
    drop(relay.wait_for(&hub.address, None).unwrap());
    assert!(relay.take(&hub.news.try_recv().unwrap()).is_err());
    assert!(lock(&relay.0.waiting).is_empty());
}

#[test]
fn a_relay_can_be_for_some_hubs_only() {
    let allowed = Some(BTreeSet::from([hash_secret(TOKEN)]));
    let relay = Relay::new(Limits { allowed, ..Limits::default() });
    assert!(relay.register(TOKEN, None).is_ok());
    let other = relay.register("another token that is long enough", None);
    assert_eq!(other.err().unwrap().code(), "not_allowed");
    assert_eq!(relay.register("short", None).err().unwrap().code(), "weak_token");
}

fn guest(owner: &str) -> Guest {
    Guest { owner: owner.into(), open: Arc::default() }
}

#[test]
fn people_see_and_reach_only_their_own_hubs() {
    let relay = Relay::new(Limits { hubs_each: 1, ..Limits::default() });
    let (alice, bob) = (guest("alice"), guest("bob"));
    let hub = relay.register(TOKEN, Some(alice.clone())).unwrap();
    let about = About { name: "home".into(), version: "1".into() };
    hub.describe(Said { about, ..Said::default() });
    assert_eq!(relay.hubs_of(&alice)[0].1.name, "home");
    assert_eq!(relay.hubs_of(&bob).len(), 0);
    let foreign = relay.wait_for(&hub.address, Some(&bob)).err().unwrap();
    let missing = relay.wait_for("missing", Some(&bob)).err().unwrap();
    assert_eq!((foreign.code(), foreign.message()), (missing.code(), missing.message()));
    assert!(relay.wait_for(&hub.address, None).is_err());
    assert!(relay.wait_for(&hub.address, Some(&guest("alice"))).is_ok());
    let second = relay.register("another token that is long enough", Some(alice.clone()));
    assert_eq!(second.err().unwrap().code(), "too_many_hubs");
    let again = relay.register(TOKEN, Some(alice.clone())).unwrap();
    drop(hub);
    assert_eq!(relay.hubs_of(&alice).len(), 1, "the earlier connection takes nothing with it");
    // The same hub, after its user signed in as someone else.
    let moved = relay.register(TOKEN, Some(bob.clone())).unwrap();
    assert!(relay.hubs_of(&alice).is_empty() && relay.hubs_of(&bob).len() == 1);
    drop((again, moved));
    assert!(lock(&relay.0.hubs).owned.is_empty());
}

const NAMES: &str = "hubs.example.com";

fn open_to_strangers(outside: bool) -> Said {
    Said { outside, ..Said::default() }
}

#[test]
fn strangers_reach_only_hubs_that_want_them_and_leave_apps_their_room() {
    let names = Some(NAMES.parse().unwrap());
    let limits = Limits { names, connections: 1, visitors: 1, ..Limits::default() };
    let relay = Relay::new(limits);
    let mut hub = relay.register(TOKEN, Some(guest("alice"))).unwrap();
    let name = Names::name_of(&hub.address);
    assert!(relay.wait_as_stranger(&name).is_none(), "off until the hub says so");
    hub.describe(open_to_strangers(true));
    assert!(relay.wait_as_stranger(&hub.address).is_none() && relay.wait_as_stranger("").is_none());
    let (waiting, open) = relay.wait_as_stranger(&name).unwrap().unwrap();
    assert!(hub.strangers.try_recv().is_ok() && hub.news.try_recv().is_err());
    assert_eq!(relay.wait_as_stranger(&name).unwrap().err().unwrap().code(), "too_many_connections");
    let _app = relay.wait_for(&hub.address, Some(&guest("alice"))).unwrap();

    let again = relay.register(TOKEN, Some(guest("alice"))).unwrap();
    drop(hub);
    assert!(relay.wait_as_stranger(&name).unwrap().is_err(), "still named, and the connection still counts");
    drop(waiting);
    assert!(relay.wait_as_stranger(&name).unwrap().is_ok());
    again.describe(open_to_strangers(true));
    assert!(!open.is_cancelled());
    again.describe(open_to_strangers(false));
    assert!(open.is_cancelled() && relay.wait_as_stranger(&name).is_none());
    again.describe(open_to_strangers(true));
    drop(again);
    assert!(relay.wait_as_stranger(&name).is_none() && lock(&relay.0.hubs).named.is_empty());
}

#[test]
fn a_name_belongs_to_one_hub_for_ever() {
    let relay = Relay::new(Limits { names: Some(NAMES.parse().unwrap()), ..Limits::default() });
    let hub = relay.register(TOKEN, Some(guest("alice"))).unwrap();
    hub.describe(open_to_strangers(true));
    let address = hub.web_address();
    drop(hub);
    let other = relay.register("another token that is long enough", Some(guest("bob"))).unwrap();
    other.describe(open_to_strangers(true));
    assert_ne!(other.web_address(), address);
    let back = relay.register(TOKEN, Some(guest("alice"))).unwrap();
    assert!(back.web_address() == address && address.is_some());
    // Another person who signed in with the same hub has to turn it on again.
    back.describe(open_to_strangers(true));
    let moved = relay.register(TOKEN, Some(guest("bob"))).unwrap();
    assert!(relay.wait_as_stranger(&Names::name_of(&moved.address)).is_none());
}

#[test]
fn a_relay_without_a_domain_gives_no_names() {
    let relay = relay(1);
    let hub = relay.register(TOKEN, None).unwrap();
    hub.describe(open_to_strangers(true));
    assert!(hub.web_address().is_none());
    assert!(relay.wait_as_stranger(&Names::name_of(&hub.address)).is_none());
}
