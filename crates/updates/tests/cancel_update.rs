use huxflux_policy::Caller;
use huxflux_updates::{Automatic, When, cancel_update};

use crate::support::World;

#[tokio::test]
async fn what_the_user_takes_back_is_not_installed() {
    let mut world = World::new().await;
    world.change(None, Some(Automatic::Look)).await;
    world.publish("stable", "1.1.0");
    world.pass().await;
    world.install("1.1.0", When::Idle).await.unwrap();
    assert_eq!(world.state().await.wanted, Some(When::Idle));
    world.hub.write(|tx| cancel_update(tx, Caller::User)).await.unwrap();
    world.pass().await;
    assert_eq!(world.state().await.wanted, None);
    assert_eq!(world.orders(), [""; 0]);
}
