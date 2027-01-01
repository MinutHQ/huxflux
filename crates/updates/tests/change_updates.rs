use huxflux_kernel::AgentId;
use huxflux_policy::{Caller, Subject};
use huxflux_releases::Channel;
use huxflux_updates::{Automatic, ChangeUpdates, change_updates};

use crate::support::{HOUR, World};

impl World {
    pub(crate) async fn change(&self, channel: Option<Channel>, automatic: Option<Automatic>) {
        let change = ChangeUpdates { channel, automatic };
        self.hub.write(move |tx| change_updates(tx, Caller::User, change)).await.unwrap();
    }
}

#[tokio::test]
async fn stable_versions_come_by_themselves_and_others_when_the_user_says_so() {
    let mut world = World::new().await;
    world.publish("stable", "1.1.0");
    world.publish("beta", "1.2.0-beta.1");
    world.change(Some(Channel::Beta), None).await;
    world.pass().await;
    let state = world.state().await;
    assert_eq!((state.automatic, state.available.unwrap().version), (Automatic::Look, "1.2.0-beta.1".into()));
    assert_eq!(world.orders(), [""; 0]);
    world.change(None, Some(Automatic::Install)).await;
    world.pass().await;
    assert_eq!(world.orders(), ["switch 1.2.0-beta.1"]);
    world.change(Some(Channel::Stable), None).await;
    assert!(world.state().await.available.is_none(), "what was found is of the other channel");
    world.pass().await;
    assert_eq!(world.orders(), ["switch 1.1.0"]);
}

#[tokio::test]
async fn nothing_is_asked_over_the_network_if_the_user_wants_nothing() {
    let mut world = World::new().await;
    world.publish("stable", "1.1.0");
    world.change(None, Some(Automatic::Nothing)).await;
    world.pass().await;
    assert_eq!(world.state().await.checked_at_ms, None);
}

#[tokio::test]
async fn it_looks_again_after_some_hours() {
    let mut world = World::new().await;
    world.change(None, Some(Automatic::Look)).await;
    world.pass().await;
    world.publish("stable", "1.1.0");
    world.clock.advance(5 * HOUR);
    world.pass().await;
    assert!(world.state().await.available.is_none());
    world.clock.advance(HOUR);
    world.pass().await;
    let available = world.state().await.available.unwrap();
    assert_eq!((available.version.as_str(), available.notes[0].title.as_str()), ("1.1.0", "Faster"));
}

#[tokio::test]
async fn only_the_user_can_change_it() {
    let world = World::new().await;
    let agent = Caller::Agent(Subject { agent: AgentId::generate(), project: None });
    let changed = world.hub.write(move |tx| change_updates(tx, agent, ChangeUpdates::default())).await;
    assert!(changed.is_err());
}
