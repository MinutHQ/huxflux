//! A hub that was restored from an old copy finds sandboxes that it doesn't know. They can hold newer work.

use huxflux_kernel::{AgentId, SandboxId};
use huxflux_policy::{Caller, Subject};
use huxflux_sandboxes::{Fate, Unknown, keep_unknown, remove_sandbox, unknown_sandboxes};

use crate::support::World;

fn agent() -> Caller {
    Caller::Agent(Subject { agent: AgentId::generate(), project: None })
}

async fn until(world: &World, wanted: impl Fn(&[Unknown]) -> bool) -> Vec<Unknown> {
    let mut events = world.hub.store.subscribe();
    loop {
        let all = world.hub.read(unknown_sandboxes).await;
        if wanted(&all) {
            return all;
        }
        events.recv().await.unwrap();
    }
}

async fn restored() -> (World, SandboxId) {
    let (world, id) = (World::cloud(), SandboxId::generate());
    world.kind.make(id, true);
    world.serve();
    let all = until(&world, |all| !all.is_empty()).await;
    let seen: Vec<_> = all.iter().map(|one| (one.id, one.fate, one.is_running)).collect();
    assert_eq!(seen, [(id, Fate::Undecided, true)]);
    (world, id)
}

#[tokio::test]
async fn it_stays_until_the_user_deletes_it_with_its_work() {
    let (world, id) = restored().await;
    // Everything that the service does around it leaves it alone.
    world.create(None).await;
    world.until(|all| all[0].is_running).await;
    assert_eq!((world.kind.asked(), world.kind.count()), (vec!["start new".into()], 2));

    let agent = agent();
    let refused = world.hub.write(move |tx| remove_sandbox(tx, agent, id, true)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    let refused = world.hub.write(move |tx| remove_sandbox(tx, Caller::User, id, false)).await;
    assert_eq!(refused.unwrap_err().code(), "work_at_risk");
    assert_eq!(world.hub.read(unknown_sandboxes).await[0].fate, Fate::Undecided);

    world.kind.fail(Some("The service is down."));
    world.hub.write(move |tx| remove_sandbox(tx, Caller::User, id, true)).await.unwrap();
    let all = until(&world, |all| all[0].problem.is_some()).await;
    assert_eq!(all[0].problem.as_deref(), Some("Deleting it failed. The service is down."));
    world.kind.fail(None);
    world.look().await;
    until(&world, <[_]>::is_empty).await;
    assert_eq!(world.kind.count(), 1);
}

#[tokio::test]
async fn one_that_is_kept_is_never_touched_and_goes_when_it_ends() {
    let (world, id) = restored().await;
    let agent = agent();
    let refused = world.hub.write(move |tx| keep_unknown(tx, agent, id)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    let other = SandboxId::generate();
    let missing = world.hub.write(move |tx| keep_unknown(tx, Caller::User, other)).await;
    assert_eq!(missing.unwrap_err().code(), "sandbox_not_found");
    world.hub.write(move |tx| keep_unknown(tx, Caller::User, id)).await.unwrap();
    world.create(None).await;
    world.until(|all| all[0].is_running).await;
    assert_eq!(world.hub.read(unknown_sandboxes).await[0].fate, Fate::Kept);
    assert_eq!(world.kind.asked(), ["start new"]);
    world.kind.vanish();
    world.look().await;
    until(&world, <[_]>::is_empty).await;
}
