use crate::support::{alone, hub};
use huxflux_policy::{Action, Caller, Level, Scope, copy_levels, level_for};

#[tokio::test]
async fn a_new_agent_may_never_do_more_than_the_one_that_started_it() {
    let (hub, me, new) = (hub(), alone(), alone());
    hub.set(Caller::Agent(me), Scope::Agent(me.agent), Action::MergeMain, Level::Never).await.unwrap();
    hub.write(move |tx| copy_levels(tx, me.agent, new.agent)).await.unwrap();
    let level = |action| hub.store.read(move |connection| level_for(connection, new, action));
    assert_eq!(level(Action::MergeMain).await.unwrap(), Level::Never);
    assert_eq!(level(Action::StartWorker).await.unwrap(), Level::Always, "only what was set");
}
