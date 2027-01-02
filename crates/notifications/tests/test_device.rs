use crate::support::{MOMENT, User, World};
use huxflux_kernel::DeviceId;
use huxflux_notifications::{Failure, test_device};

#[tokio::test]
async fn the_user_can_try_out_a_device_and_sees_why_it_fails() {
    let world = World::new().await;
    let one = world.phone("one").await;
    world.phone("two").await;
    world.phones.fail([Failure::Refused { message: "No key".into() }]);
    world.run(move |tx| test_device(tx, User, one)).await;
    world.settle().await;
    assert_eq!(world.phones.heard("one"), ["Huxflux: Notifications work on this device."]);
    assert_eq!(world.devices().await[0].problem.as_deref(), Some("No key"));

    world.run(move |tx| test_device(tx, User, one)).await;
    world.pass(MOMENT).await;
    assert_eq!((world.phones.heard("one").len(), world.phones.heard("two").len()), (1, 0));
    assert_eq!(world.devices().await[0].problem, None);
    let unknown = world.hub.write(|tx| test_device(tx, User, DeviceId::generate())).await;
    assert_eq!(unknown.unwrap_err().code(), "device_not_found");
}
