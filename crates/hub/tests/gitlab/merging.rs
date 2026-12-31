//! What no other code host does when something is merged.

use huxflux_hostkit::{Place, check, merge, pull};
use huxflux_pulls::{
    CheckState, CodeHost, Details, HostCapability, HostErrorKind, MergeMethod, MergeOrder, Mergeable,
    Merging, PullState, Reason,
};
use serde_json::json;

use super::{Asked, place};

const APP: &str = "me/app";

async fn with(change: impl FnOnce(&mut Details)) -> Asked {
    let place = place().await;
    place.server.add(APP, None);
    let mut one = pull(APP, 1, "fix/a", "c1", place.now_ms());
    change(&mut one);
    place.server.put(APP, one);
    place
}

fn order(method: MergeMethod) -> MergeOrder {
    MergeOrder {
        commit: "c1".into(),
        method,
        title: Some("Title".into()),
        text: Some("Why".into()),
        joins_queue: false,
        skip_requirements: false,
    }
}

async fn send(place: &Asked, order: &MergeOrder) -> Result<Merging, HostErrorKind> {
    place.host.merge(APP, 1, order).await.result.map_err(|error| error.kind)
}

/// The usual way to merge in GitLab goes past the train, and nobody would notice.
#[tokio::test]
async fn nothing_goes_past_a_merge_train() {
    let place = with(|_| {}).await;
    place.server.set(APP, |project| project.has_trains = true);
    let state = place.host.merge_state(APP, 1).await.result.unwrap();
    let reasons: Vec<_> = state.blockers.iter().map(|one| (one.reason, one.can_skip)).collect();
    assert_eq!(reasons, [(Reason::MergeQueue, false)]);
    let direct = order(MergeMethod::Merge);
    assert_eq!(send(&place, &direct).await, Err(HostErrorKind::Conflict));
    assert_eq!(place.server.merged(), Vec::<String>::new());
    let queued = MergeOrder { joins_queue: true, ..direct };
    assert_eq!(send(&place, &queued).await, Ok(Merging::Queued));
    assert!(place.host.merge_state(APP, 1).await.result.unwrap().is_queued);
    assert!(place.host.details(APP, &[1]).await.result.unwrap()[0].merge.is_queued);
    assert_eq!(place.server.merged(), Vec::<String>::new());
}

#[tokio::test]
async fn requirements_are_never_skipped() {
    let place = with(|one| one.merge = merge(Mergeable::No, &[Reason::ReviewNeeded])).await;
    let capabilities = place.host.describe().capabilities;
    assert!(!capabilities.contains(&HostCapability::MergePastRequirements), "{capabilities:?}");
    assert!(!place.host.merge_state(APP, 1).await.result.unwrap().may_skip);
    let past = MergeOrder { skip_requirements: true, ..order(MergeMethod::Merge) };
    assert_eq!(send(&place, &past).await, Err(HostErrorKind::Unsupported));
}

#[tokio::test]
async fn what_stands_in_the_way_is_said_in_words() {
    let place = with(|one| {
        one.merge = merge(Mergeable::No, &[Reason::ChecksFailing]);
        one.checks = vec![check("lint", "c1", CheckState::Failed), check("test", "c1", CheckState::Passed)];
    })
    .await;
    let blockers = async || place.host.merge_state(APP, 1).await.result.unwrap().blockers;
    let found = blockers().await;
    assert_eq!(
        (found.len(), found[0].reason, found[0].name.as_deref()),
        (1, Reason::ChecksFailing, Some("lint"))
    );
    for (status, reason, words) in [
        ("merge_request_blocked", Reason::Other, "Another merge request has to be merged first."),
        ("something_new", Reason::Other, "GitLab says: something_new."),
    ] {
        place.server.differs("merge_requests/1", json!({ "detailed_merge_status": status }));
        let found = blockers().await;
        assert_eq!((found[0].reason, found[0].note.as_deref()), (reason, Some(words)));
    }
    let unable = json!({ "detailed_merge_status": "mergeable", "user": { "can_merge": false } });
    place.server.differs("merge_requests/1", unable);
    assert_eq!(blockers().await[0].reason, Reason::NotAllowed);
}

/// GitLab uses the same number for this as for a token that has ended, and that would stop everything else.
#[tokio::test]
async fn someone_without_the_right_to_merge_stays_signed_in() {
    let place = with(|_| {}).await;
    place.server.set(APP, |project| project.can_merge = false);
    assert_eq!(send(&place, &order(MergeMethod::Merge)).await, Err(HostErrorKind::NotAllowed));
}

#[tokio::test]
async fn the_ways_to_merge_come_from_the_project() {
    let place = with(|_| {}).await;
    for (method, squash, expected, usual) in [
        ("merge", "default_off", vec![MergeMethod::Merge, MergeMethod::Squash], MergeMethod::Merge),
        ("rebase_merge", "never", vec![MergeMethod::Merge], MergeMethod::Merge),
        ("ff", "default_off", vec![MergeMethod::Rebase, MergeMethod::Squash], MergeMethod::Rebase),
        ("ff", "always", vec![MergeMethod::Squash], MergeMethod::Squash),
    ] {
        place.server.differs("", json!({ "merge_method": method, "squash_option": squash }));
        let state = place.host.merge_state(APP, 1).await.result.unwrap();
        assert_eq!((state.methods, state.usual), (expected, Some(usual)), "{method} {squash}");
    }
    place.server.differs("merge_requests/1", json!({ "squash_on_merge": true }));
    place.server.differs("", json!({}));
    let state = place.host.merge_state(APP, 1).await.result.unwrap();
    assert_eq!(state.usual, Some(MergeMethod::Squash));
}

#[tokio::test]
async fn the_text_belongs_to_the_commit_that_is_made() {
    for (method, field) in
        [(MergeMethod::Squash, "squash_commit_message"), (MergeMethod::Merge, "merge_commit_message")]
    {
        let place = with(|_| {}).await;
        let order = MergeOrder { title: None, ..order(method) };
        assert_eq!(send(&place, &order).await, Ok(Merging::Merged));
        let is_squash = method == MergeMethod::Squash;
        let expected = json!({ "sha": "c1", "squash": is_squash, field: "Title 1\n\nWhy" });
        assert_eq!(place.server.orders(), [expected]);
    }
}

/// A draft is only a word in the title, which people write in several ways.
#[tokio::test]
async fn the_word_for_a_draft_leaves_the_title() {
    for title in ["Draft: Add it", "[Draft] Add it", "(draft) Draft: Add it"] {
        let place = with(|one| {
            (one.summary.state, one.summary.title) = (PullState::Draft, title.into());
        })
        .await;
        let ready = place.host.set_draft(APP, 1, false).await.result.unwrap();
        assert_eq!((ready.state, ready.title.as_str()), (PullState::Open, "Add it"), "{title}");
    }
}

#[tokio::test]
async fn a_name_can_be_nothing_but_a_name() {
    let place = with(|_| {}).await;
    for name in ["ann\n/merge", "ann /approve", ""] {
        let asked = place.host.ask_reviewers(APP, 1, &[name.into()]).await;
        assert_eq!(asked.result.unwrap_err().kind, HostErrorKind::Conflict, "{name}");
    }
    assert_eq!(place.requests(), 0);
}
