use huxflux_kernel::{AgentId, MachineId};
use huxflux_policy::{Caller, Subject};
use huxflux_sandboxes::{Stage, note_user, wake_sandbox};

use crate::support::World;

#[tokio::test]
async fn one_that_is_not_paused_stays_as_it_is() {
    let world = World::cloud();
    world.kind.keep_files();
    world.create(None).await;
    let before = world.all().await;
    let machine = before[0].machine;
    for machine in [machine, MachineId::generate()] {
        assert!(!world.hub.write(move |tx| wake_sandbox(tx, Caller::User, machine)).await.unwrap());
        world.hub.write(move |tx| note_user(tx, machine)).await.unwrap();
    }
    assert_eq!((world.all().await, before[0].stage), (before.clone(), Stage::Usual));
    let agent = Caller::Agent(Subject { agent: AgentId::generate(), project: None });
    let refused = world.hub.write(move |tx| wake_sandbox(tx, agent, machine)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
}
