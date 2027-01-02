use huxflux_protocol::{MachineUpdate, UpdateMachine, UpdateStep};
use huxflux_testkit::Runner;
use huxflux_updates::{Automatic, When};

use crate::support::{HOUR, World};

async fn asked(world: &mut World, runner: &mut Runner, answer: MachineUpdate) -> UpdateMachine {
    let question = tokio::join!(world.pass(), runner.answer(&answer)).1;
    serde_json::from_value(question.data).unwrap()
}

#[tokio::test]
async fn machines_follow_the_hub_and_get_what_was_signed() {
    let mut world = World::new().await;
    world.publish("stable", "1.0.0");
    world.pass().await;
    let (older, same) = (world.hub.pair().await, world.hub.pair().await);
    let mut runner = world.hub.connect_with_version(older, "0.9.0").await;
    let _same = world.hub.connect_with_version(same, "1.0.0").await;
    let step = Some(UpdateStep::Waiting { agents: 0, programs: 1 });
    let waits = MachineUpdate { step: step.clone(), problem: None };
    let question = asked(&mut world, &mut runner, waits.clone()).await;
    assert_eq!((question.version.as_str(), question.spare_programs), ("1.0.0", true));
    assert!(question.release.unwrap().content.contains("\"1.0.0\""));
    let of = async |world: &World, id| {
        world.state().await.machines.into_iter().find(|one| one.machine == id).unwrap()
    };
    assert_eq!((of(&world, older).await.step, of(&world, same).await.step), (step, None));

    world.install("1.0.0", When::Idle).await.unwrap();
    let question = asked(&mut world, &mut runner, waits.clone()).await;
    assert!(question.spare_programs, "whoever waits for agents doesn't want to lose programs");
    world.install("1.0.0", When::Now).await.unwrap();
    assert!(!asked(&mut world, &mut runner, waits).await.spare_programs, "the user doesn't want to wait");
}

/// The one that the hub found last can be newer than its own.
#[tokio::test]
async fn a_machine_never_gets_ahead_of_its_hub() {
    let mut world = World::new().await;
    world.publish("stable", "1.0.0");
    world.pass().await;
    world.publish("stable", "1.1.0");
    world.change(None, Some(Automatic::Look)).await;
    world.clock.advance(6 * HOUR);
    world.pass().await;
    let machine = world.hub.pair().await;
    let mut runner = world.hub.connect_with_version(machine, "0.9.0").await;
    let question = asked(&mut world, &mut runner, MachineUpdate::default()).await;
    assert!(question.release.unwrap().content.contains("\"1.0.0\""));
}

#[tokio::test]
async fn a_machine_that_is_too_old_says_what_to_do() {
    let mut world = World::new().await;
    let machine = world.hub.pair().await;
    let mut runner = world.hub.connect_with_version(machine, "0.9.0").await;
    tokio::join!(world.pass(), runner.refuse("unknown_question"));
    let problem = world.state().await.machines[0].problem.clone().unwrap();
    assert!(problem.contains("Install it again there"), "{problem}");
}
