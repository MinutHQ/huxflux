//! Which merges are sent to the host, and which aren't.

use crate::support::{MINUTE, Worker, World, blocker, open};
use huxflux_kernel::PullId;
use huxflux_policy::{Caller, Subject};
use huxflux_pulls::{
    HostErrorKind, MergeMethod, MergeOutcome, MergeProgress, MergePull, PullState, Reason, merge_options,
    merge_pull,
};

pub(crate) fn order(commit: &str) -> MergePull {
    MergePull {
        commit: commit.into(),
        method: None,
        title: None,
        text: None,
        delete_line: false,
        skip_requirements: None,
    }
}

fn past(commit: &str, skip: &[&str]) -> MergePull {
    MergePull { skip_requirements: Some(skip.iter().map(|id| (*id).into()).collect()), ..order(commit) }
}

pub(crate) async fn merge(world: &World, id: PullId, order: MergePull) -> Result<MergeOutcome, &'static str> {
    merge_pull(&world.hub.store, &world.hosts(), Caller::User, id, order).await.map_err(|error| error.code())
}

/// With one open pull request, whose newest commit is `c1`.
pub(crate) async fn ready() -> (World, Worker, PullId) {
    let mut world = World::new().await;
    let worker = world.worker().await;
    world.host.put(open(1, "a", "c1", &world.clock));
    world.publish(worker, "a", "c1").await;
    world.settle().await;
    world.host.requests();
    let id = world.id(1).await;
    (world, worker, id)
}

/// What was asked to be merged since the last call.
fn merges(world: &World) -> Vec<String> {
    let mut requests = world.host.requests();
    requests.retain(|request| request.starts_with("merge ") && !request.starts_with("merge state"));
    requests
}

const MERGED: MergeOutcome =
    MergeOutcome { progress: MergeProgress::Merged, is_line_deleted: None, problem: None };

#[tokio::test]
async fn it_is_merged_the_usual_way_or_the_chosen_one() {
    let (mut world, worker, id) = ready().await;
    assert_eq!(merge(&world, id, order("c1")).await, Ok(MERGED));
    assert_eq!(merges(&world), ["merge 1 c1 Squash"]);

    world.host.put(open(2, "b", "c2", &world.clock));
    world.publish(worker, "b", "c2").await;
    world.settle().await;
    let id = world.id(2).await;
    let rebase = MergePull { method: Some(MergeMethod::Rebase), ..order("c2") };
    assert_eq!(merge(&world, id, rebase).await, Err("method_not_allowed"));
    let chosen = MergePull { method: Some(MergeMethod::Merge), ..order("c2") };
    assert_eq!(merge(&world, id, chosen).await, Ok(MERGED));
    assert_eq!(merges(&world), ["merge 2 c2 Merge"]);
}

#[tokio::test]
async fn an_administrators_ordinary_merge_never_skips_anything() {
    let (world, _, id) = ready().await;
    world.host.rules(1, |rules| {
        rules.may_skip = true;
        rules.blockers = vec![blocker(Reason::ChecksFailing, Some("test"))];
    });
    let options = merge_options(&world.hub.store, &world.hosts(), Caller::User, id).await.unwrap();
    assert!(!options.can_merge && options.can_skip);
    assert_eq!(options.blockers[0].text, "The check test failed.");
    assert_eq!(merge(&world, id, order("c1")).await, Err("cannot_merge"));
    assert_eq!(merges(&world), [""; 0], "the host isn't even asked");
}

/// What comes up between reading and merging would be skipped otherwise.
#[tokio::test]
async fn the_host_is_not_told_to_skip_just_because_the_user_may() {
    let (world, _, id) = ready().await;
    world.host.rules(1, |rules| rules.may_skip = true);
    assert_eq!(merge(&world, id, order("c1")).await, Ok(MERGED));
    assert_eq!(merges(&world), ["merge 1 c1 Squash"]);
}

#[tokio::test]
async fn it_goes_past_exactly_what_was_agreed_to_and_remembers_it() {
    let (world, _, id) = ready().await;
    world.host.rules(1, |rules| {
        rules.may_skip = true;
        rules.blockers =
            vec![blocker(Reason::ChecksFailing, Some("test")), blocker(Reason::ReviewNeeded, None)];
    });
    let one = past("c1", &["checks_failing:test"]);
    assert_eq!(merge(&world, id, one).await, Err("requirements_changed"));
    assert_eq!(merges(&world), [""; 0]);
    let both = past("c1", &["checks_failing:test", "review_needed"]);
    assert_eq!(merge(&world, id, both).await, Ok(MERGED));
    assert_eq!(merges(&world), ["merge 1 c1 Squash past the rules"]);
    let done = world.pull(1).await.user_merge.unwrap();
    let skipped: Vec<_> = done.skipped.iter().map(|one| one.text.as_str()).collect();
    assert_eq!((done.by.as_str(), done.progress), ("user", MergeProgress::Merged));
    assert_eq!(skipped, ["The check test failed.", "An approval is missing."]);
}

#[tokio::test]
async fn agreeing_to_what_no_longer_stands_in_the_way_is_an_ordinary_merge() {
    let (world, _, id) = ready().await;
    assert_eq!(merge(&world, id, past("c1", &["review_needed"])).await, Ok(MERGED));
    assert_eq!(merges(&world), ["merge 1 c1 Squash"]);
    assert_eq!(world.pull(1).await.user_merge.unwrap().skipped, []);
}

#[tokio::test]
async fn nobody_goes_past_conflicts_or_without_the_right_to() {
    let (world, _, id) = ready().await;
    world.host.rules(1, |rules| rules.blockers = vec![blocker(Reason::ReviewNeeded, None)]);
    assert_eq!(merge(&world, id, past("c1", &["review_needed"])).await, Err("cannot_skip"));
    world.host.rules(1, |rules| {
        rules.may_skip = true;
        rules.blockers = vec![blocker(Reason::Conflicts, None)];
    });
    assert_eq!(merge(&world, id, past("c1", &["conflicts"])).await, Err("cannot_skip"));
    assert_eq!(merges(&world), [""; 0]);
}

#[tokio::test]
async fn a_commit_that_the_user_has_not_seen_is_never_merged() {
    let (world, _, id) = ready().await;
    world.host.update(1, |details| details.summary.commit = "c2".into());
    assert_eq!(merge(&world, id, order("c1")).await, Err("newer_commit"));
    assert_eq!(merges(&world), [""; 0]);
    world.host.push_before_merge("c3");
    assert_eq!(merge(&world, id, order("c2")).await, Err("newer_commit"), "in the last moment");
    assert!(world.pull(1).await.user_merge.is_none());
    world.settle().await;
    let pull = world.pull(1).await.summary.unwrap();
    assert_eq!((pull.state, pull.commit.as_str()), (PullState::Open, "c3"), "it was read again");
}

#[tokio::test]
async fn after_a_lost_answer_it_is_not_merged_twice() {
    let (world, _, id) = ready().await;
    world.host.lose_answer();
    assert_eq!(merge(&world, id, order("c1")).await, Err("unavailable"));
    assert_eq!(world.pull(1).await.user_merge.unwrap().progress, MergeProgress::Asked);
    assert_eq!(merge(&world, id, order("c1")).await, Ok(MERGED));
    assert_eq!(merges(&world), ["merge 1 c1 Squash"]);
    assert_eq!(merge(&world, id, order("c0")).await, Err("newer_commit"), "that isn't what was merged");
    let done = world.pull(1).await.user_merge.unwrap();
    assert_eq!((done.progress, done.commit.as_str()), (MergeProgress::Merged, "c1"));
}

#[tokio::test]
async fn two_at_once_are_one() {
    let (world, _, id) = ready().await;
    let (first, second) = tokio::join!(merge(&world, id, order("c1")), merge(&world, id, order("c1")));
    assert!(first.is_ok() || second.is_ok());
    assert_eq!(merges(&world).len(), 1, "{first:?} {second:?}");
}

#[tokio::test]
async fn one_that_looked_before_the_other_was_done_does_not_merge_again() {
    let (world, _, id) = ready().await;
    world.host.hold();
    let late = async {
        world.host.until_held().await;
        let first = merge(&world, id, order("c1")).await;
        world.host.release();
        first
    };
    let (second, first) = tokio::join!(merge(&world, id, order("c1")), late);
    assert_eq!((first, second), (Ok(MERGED), Ok(MERGED)));
    assert_eq!(merges(&world), ["merge 1 c1 Squash"]);
}

#[tokio::test]
async fn a_host_that_refuses_leaves_everything_as_it_was() {
    let (world, _, id) = ready().await;
    // The first one is about what stands in the way.
    for (kind, code) in [
        (HostErrorKind::Conflict, "conflict"),
        (HostErrorKind::NotAllowed, "not_allowed"),
        (HostErrorKind::RateLimited { until_ms: None }, "rate_limited"),
    ] {
        world.host.fail(&[kind]);
        assert_eq!(merge(&world, id, order("c1")).await, Err(code));
    }
    let pull = world.pull(1).await;
    assert!(pull.user_merge.is_none() && pull.summary.unwrap().state == PullState::Open);
    assert_eq!(merge(&world, id, order("c1")).await, Ok(MERGED));
}

#[tokio::test]
async fn a_closed_one_is_not_merged() {
    let (world, _, id) = ready().await;
    world.host.close(1, PullState::Closed);
    assert_eq!(merge(&world, id, order("c1")).await, Err("pull_closed"));
    assert_eq!(merges(&world), [""; 0]);
}

#[tokio::test]
async fn it_waits_a_little_for_a_host_that_takes_its_time() {
    let (world, _, id) = ready().await;
    world.host.rules(1, |rules| rules.pending = 1);
    assert_eq!(merge(&world, id, order("c1")).await, Ok(MERGED));

    let (world, _, id) = ready().await;
    world.host.rules(1, |rules| rules.pending = 9);
    let hosts = world.hosts().with_patience(std::time::Duration::ZERO);
    let outcome = merge_pull(&world.hub.store, &hosts, Caller::User, id, order("c1")).await.unwrap();
    assert_eq!(outcome.progress, MergeProgress::Asked);
    assert_eq!(world.pull(1).await.user_merge.unwrap().progress, MergeProgress::Asked);
    world.host.close(1, PullState::Merged);
    world.pass(MINUTE).await;
    assert_eq!(world.pull(1).await.user_merge.unwrap().progress, MergeProgress::Merged);
}

#[tokio::test]
async fn the_line_is_deleted_only_after_the_merge_and_only_if_asked() {
    let (world, _, id) = ready().await;
    let with_line = || MergePull { delete_line: true, ..order("c1") };
    world.host.rules(1, |rules| rules.blockers = vec![blocker(Reason::MergeQueue, None)]);
    let outcome = merge(&world, id, with_line()).await.unwrap();
    assert_eq!((outcome.progress, outcome.is_line_deleted), (MergeProgress::Queued, Some(false)));
    assert!(!world.host.requests().iter().any(|request| request.starts_with("delete")));

    let (world, _, id) = ready().await;
    let outcome = merge(&world, id, with_line()).await.unwrap();
    assert_eq!((outcome.progress, outcome.is_line_deleted), (MergeProgress::Merged, Some(true)));
    assert_eq!(world.host.requests().last().unwrap(), "delete me/app a c1");
    // Repeated because the user wants to be sure, when the host has no answer to the second question.
    world.host.break_repository("me/app", None);
    let again = merge(&world, id, with_line()).await.unwrap();
    assert_eq!(again.is_line_deleted, Some(true));
}

#[tokio::test]
async fn only_the_user_can_merge() {
    let (world, worker, id) = ready().await;
    let agent = Caller::Agent(Subject { agent: worker.agent, project: None });
    for caller in [agent, Caller::Outside(huxflux_kernel::ConnectionId::generate())] {
        let error = merge_pull(&world.hub.store, &world.hosts(), caller, id, order("c1")).await.unwrap_err();
        assert_eq!(error.code(), "user_only");
        let error = merge_options(&world.hub.store, &world.hosts(), caller, id).await.unwrap_err();
        assert_eq!(error.code(), "user_only");
    }
    assert_eq!(world.host.requests(), [""; 0]);
}
