use huxflux_kernel::AgentId;
use huxflux_policy::{Caller, Subject};
use huxflux_sandboxes::set_pause;

use crate::support::World;

#[tokio::test]
async fn the_user_chooses_when_it_is_paused_or_never() {
    let world = World::cloud();
    world.kind.keep_files();
    let id = world.create(None).await;
    assert_eq!(world.all().await[0].pause_minutes, Some(10));
    let agent = Caller::Agent(Subject { agent: AgentId::generate(), project: None });
    for (caller, minutes, expected) in [
        (Caller::User, Some(30), Ok(Some(30))),
        (Caller::User, None, Ok(None)),
        (Caller::User, Some(5), Err("invalid_minutes")),
        (agent, Some(30), Err("user_only")),
    ] {
        let kinds = world.kinds();
        let done = world.hub.write(move |tx| set_pause(tx, caller, &kinds, id, minutes)).await;
        let now = world.all().await[0].pause_minutes;
        assert_eq!(done.map(|()| now).map_err(|error| error.code()), expected);
    }
}

#[tokio::test]
async fn one_that_forgets_its_files_can_not_be_paused() {
    let world = World::cloud();
    let id = world.create(None).await;
    let kinds = world.kinds();
    let done = world.hub.write(move |tx| set_pause(tx, Caller::User, &kinds, id, Some(10))).await;
    assert_eq!(done.unwrap_err().code(), "cannot_pause");
}
