use huxflux_kernel::AgentId;
use huxflux_policy::{Caller, Subject};
use huxflux_sandboxes::{
    FILES_LOST, Saving, SavingChoice, Stage, remove_sandbox, run_sandbox, saving, set_saving,
    set_saving_for_all,
};

use crate::support::World;

const NEVER: SavingChoice = SavingChoice { on_delete: Some(false), on_loss: Some(false) };

#[tokio::test]
async fn one_sandbox_can_differ_from_the_others() {
    let world = World::cloud();
    world.save_on_delete().await;
    let (one, other) = (world.create(None).await, world.create(None).await);
    world.hub.write(move |tx| set_saving(tx, Caller::User, one, NEVER)).await.unwrap();
    for id in [one, other] {
        world.hub.write(move |tx| remove_sandbox(tx, Caller::User, id, false)).await.unwrap();
    }
    let all = world.all().await;
    let stage = |id| all.iter().find(|one| one.id == id).unwrap().stage;
    assert_eq!((stage(one), stage(other)), (Stage::Removed, Stage::Leaving));
}

#[tokio::test]
async fn only_the_user_chooses() {
    let world = World::cloud();
    let id = world.create(None).await;
    let agent = Caller::Agent(Subject { agent: AgentId::generate(), project: None });
    let refused = world.hub.write(move |tx| set_saving(tx, agent, id, NEVER)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    let all = Saving { on_delete: true, on_loss: false };
    let refused = world.hub.write(move |tx| set_saving_for_all(tx, agent, all)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    assert_eq!(world.hub.read(saving).await, Saving::default());
}

#[tokio::test]
async fn nothing_is_saved_against_the_users_will() {
    for keeps_files in [false, true] {
        let world = World::cloud();
        if keeps_files {
            world.kind.keep_files();
        }
        world.serve();
        let id = world.create(None).await;
        world.until(|all| all[0].is_running).await;
        world.kind.keep_unsaved(Some("No access."));
        world.kind.asked();
        world.hub.write(move |tx| set_saving(tx, Caller::User, id, NEVER)).await.unwrap();
        world.hub.write(move |tx| run_sandbox(tx, Caller::User, id, false)).await.unwrap();
        let one = world.until(|all| !all[0].is_running).await.remove(0);
        assert_eq!(world.kind.asked(), ["look", "stop"]);
        assert!(!one.is_saved && one.at_risk.is_none(), "{one:?}");
    }
}

/// A service says only after the stop whether it has the files. Then it is too late to look at them.
#[tokio::test]
async fn a_copy_counts_only_if_the_service_has_lost_the_files() {
    let world = World::cloud();
    world.kind.keep_files();
    world.serve();
    let id = world.create(None).await;
    world.until(|all| all[0].is_running).await;
    world.kind.settled();
    for lost in [None, Some(FILES_LOST)] {
        world.kind.fail_after(lost);
        world.hub.write(move |tx| run_sandbox(tx, Caller::User, id, false)).await.unwrap();
        world.until(|all| !all[0].is_running && all[0].at_risk.is_some() == lost.is_some()).await;
        assert_eq!(world.kind.settled(), [lost.is_some()]);
        world.kind.fail_after(None);
        world.hub.write(move |tx| run_sandbox(tx, Caller::User, id, true)).await.unwrap();
        world.until(|all| all[0].is_running).await;
        assert_eq!(world.kind.settled(), [false]);
    }
}
