//! Making one ready for review, and asking for another look.

use crate::{
    merge::ready,
    support::{MINUTE, World, author},
};
use huxflux_kernel::PullId;
use huxflux_policy::{Caller, Subject};
use huxflux_pulls::{
    CodeHosts, HostErrorKind, PullState, Review, ReviewState, ask_reviewers, link_pull, set_draft,
};

async fn draft(world: &World, id: PullId, is_draft: bool) -> Result<(), &'static str> {
    set_draft(&world.hub.store, &world.hosts(), Caller::User, id, is_draft)
        .await
        .map_err(|error| error.code())
}

async fn ask(world: &World, id: PullId, names: Option<&[&str]>) -> Result<Vec<String>, &'static str> {
    let names = names.map(|names| names.iter().map(|name| (*name).into()).collect());
    ask_reviewers(&world.hub.store, &world.hosts(), Caller::User, id, names)
        .await
        .map_err(|error| error.code())
}

async fn state(world: &World) -> PullState {
    world.pull(1).await.summary.unwrap().state
}

#[tokio::test]
async fn a_draft_becomes_ready_at_once_and_back() {
    let (world, _, id) = ready().await;
    draft(&world, id, true).await.unwrap();
    assert_eq!(state(&world).await, PullState::Draft);
    draft(&world, id, false).await.unwrap();
    assert_eq!(state(&world).await, PullState::Open);
    assert_eq!(world.host.requests(), ["draft 1 true", "draft 1 false"]);
    world.host.fail(&[HostErrorKind::NotAllowed]);
    assert_eq!(draft(&world, id, true).await, Err("not_allowed"));
    assert_eq!(state(&world).await, PullState::Open);
    world.host.close(1, PullState::Closed);
    world.pass(MINUTE).await;
    assert_eq!(draft(&world, id, true).await, Err("pull_closed"));
}

#[tokio::test]
async fn those_who_were_not_convinced_are_asked_again() {
    let (world, _, id) = ready().await;
    assert_eq!(ask(&world, id, None).await, Err("nobody_to_ask"));
    let review = |name: &str, state| Review {
        id: format!("{name}{state:?}"),
        author: author(name),
        state,
        text: String::new(),
        url: String::new(),
        at_ms: 0,
    };
    let reviews = vec![
        review("ann", ReviewState::Approved),
        review("ann", ReviewState::ChangesRequested),
        review("ann", ReviewState::Commented),
        review("bob", ReviewState::ChangesRequested),
        review("bob", ReviewState::Approved),
        review("eve", ReviewState::Dismissed),
        review("me", ReviewState::ChangesRequested),
        review("zoe", ReviewState::Commented),
    ];
    world.host.update(1, |details| details.reviews = reviews);
    world.pass(MINUTE).await;
    world.host.requests();
    assert_eq!(ask(&world, id, None).await.unwrap(), ["ann", "eve"]);
    assert_eq!(ask(&world, id, Some(&["bob"])).await.unwrap(), ["bob"]);
    assert_eq!(world.host.requests(), ["reviewers 1 ann eve", "reviewers 1 bob"]);
    assert_eq!(ask(&world, id, Some(&[" "])).await, Err("nobody_to_ask"));
}

#[tokio::test]
async fn only_the_user_can_and_only_where_the_host_can() {
    let (world, worker, id) = ready().await;
    let agent = Caller::Agent(Subject { agent: worker.agent, project: None });
    for caller in [agent, Caller::Outside(huxflux_kernel::ConnectionId::generate())] {
        let (store, hosts) = (&world.hub.store, world.hosts());
        assert_eq!(set_draft(store, &hosts, caller, id, true).await.unwrap_err().code(), "user_only");
        let asked = ask_reviewers(store, &hosts, caller, id, Some(vec!["ann".into()])).await;
        assert_eq!(asked.unwrap_err().code(), "user_only");
    }
    assert_eq!(world.host.requests(), [""; 0]);

    let other = std::sync::Arc::new(crate::support::Host::at("other.example", world.clock.clone()));
    let hosts = CodeHosts::new(vec![other.clone()]);
    let address =
        huxflux_pulls::PullAddress { host: "other.example".into(), repository: "me/app".into(), number: 9 };
    let id = world.hub.write(move |tx| link_pull(tx, Caller::User, worker.agent, address)).await.unwrap();
    let error = set_draft(&world.hub.store, &hosts, Caller::User, id, true).await.unwrap_err();
    assert_eq!((error.code(), other.requests()), ("unsupported", Vec::new()));
}
