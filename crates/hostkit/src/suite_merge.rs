//! Merging, drafts, reviewers and lines. A host that can't do something is left alone, and says so.

use huxflux_pulls::{
    Answer, CheckState, HostCapability, HostErrorKind, MergeMethod, MergeOrder, MergeState, Mergeable,
    Merging, PullState, Reason,
};

use crate::{Fault, Place, check, merge, pull};

const APP: &str = "me/app";
const MOST_QUESTIONS: usize = 10;

fn can(place: &dyn Place, what: HostCapability) -> bool {
    place.host().describe().capabilities.contains(&what)
}

fn assert_unsupported<T>(answer: Answer<T>) {
    let error = answer.result.err().unwrap();
    assert_eq!(error.kind, HostErrorKind::Unsupported);
}

fn order(commit: &str) -> MergeOrder {
    let (title, text) = (Some("Title".into()), Some("Text".into()));
    let (joins_queue, skip_requirements) = (false, false);
    MergeOrder {
        commit: commit.into(),
        method: MergeMethod::Squash,
        title,
        text,
        joins_queue,
        skip_requirements,
    }
}

/// A repository with one pull request that can be merged.
fn add(place: &dyn Place) {
    place.add(APP, None);
    place.put(APP, pull(APP, 1, "a", "c1", place.now_ms()));
}

async fn state(place: &dyn Place) -> MergeState {
    place.host().merge_state(APP, 1).await.result.unwrap()
}

/// Asks until the host is done with it.
async fn send(place: &dyn Place, order: &MergeOrder) -> Result<Merging, HostErrorKind> {
    let mut result = place.host().merge(APP, 1, order).await.result;
    for _ in 0..MOST_QUESTIONS {
        let Ok(Merging::Pending(ticket)) = &result else { break };
        result = place.host().merging(APP, 1, ticket).await.result;
    }
    result.map_err(|error| error.kind)
}

pub async fn one_that_is_ready_is_merged(place: &dyn Place) {
    add(place);
    if !can(place, HostCapability::Merge) {
        assert_unsupported(place.host().merge_state(APP, 1).await);
        assert_unsupported(place.host().merge(APP, 1, &order("c1")).await);
        return;
    }
    let before = state(place).await;
    assert_eq!((before.blockers, before.summary.commit.as_str()), (Vec::new(), "c1"));
    assert!(before.methods.contains(&MergeMethod::Squash), "{:?}", before.methods);
    assert_eq!(send(place, &order("c1")).await, Ok(Merging::Merged));
    assert_eq!(state(place).await.summary.state, PullState::Merged);
}

pub async fn only_the_commit_that_was_seen_is_merged(place: &dyn Place) {
    add(place);
    if !can(place, HostCapability::Merge) {
        return;
    }
    assert_eq!(send(place, &order("c0")).await, Err(HostErrorKind::Outdated));
    assert_eq!(state(place).await.summary.state, PullState::Open);
}

/// The account of the hub is one that could go past everything, which is when a host may forget to ask.
pub async fn an_ordinary_merge_skips_nothing(place: &dyn Place) {
    use Reason::{ChangesRequested, ChecksFailing, ChecksPending, Conflicts, ReviewNeeded};
    if !can(place, HostCapability::Merge) {
        return;
    }
    place.add(APP, None);
    place.make_administrator(APP);
    for reason in [Conflicts, ReviewNeeded, ChangesRequested, ChecksFailing, ChecksPending] {
        let mut one = pull(APP, 1, "a", "c1", place.now_ms());
        one.merge = merge(Mergeable::No, &[reason]);
        let state_of = if reason == ChecksFailing { CheckState::Failed } else { CheckState::Pending };
        one.checks = vec![check("test", "c1", state_of)];
        place.put(APP, one);
        let found = state(place).await;
        assert!(found.blockers.iter().any(|one| one.reason == reason), "{reason:?}: {:?}", found.blockers);
        assert!(send(place, &order("c1")).await.is_err(), "{reason:?} was skipped without a word");
        assert_eq!(state(place).await.summary.state, PullState::Open, "{reason:?}");
    }
}

pub async fn requirements_are_skipped_only_if_the_order_says_so(place: &dyn Place) {
    let can_skip = can(place, HostCapability::MergePastRequirements);
    if !can(place, HostCapability::Merge) {
        return;
    }
    place.add(APP, None);
    let past = MergeOrder { skip_requirements: true, ..order("c1") };
    let put = |reason| {
        let mut one = pull(APP, 1, "a", "c1", place.now_ms());
        one.merge = merge(Mergeable::No, &[reason]);
        place.put(APP, one);
    };
    put(Reason::ReviewNeeded);
    assert!(!state(place).await.may_skip, "it takes the right to do so");
    assert!(send(place, &past).await.is_err());
    place.make_administrator(APP);
    assert_eq!(state(place).await.may_skip, can_skip);
    put(Reason::Conflicts);
    assert!(send(place, &past).await.is_err(), "nobody can skip conflicts");
    put(Reason::ReviewNeeded);
    let sent = send(place, &past).await;
    assert_eq!(sent.is_ok(), can_skip, "{sent:?}");
}

pub async fn a_lost_answer_merges_nothing_twice(place: &dyn Place) {
    if !can(place, HostCapability::Merge) {
        return;
    }
    place.add(APP, None);
    // Whichever of its requests is the one that merges.
    for after in 0..6 {
        place.put(APP, pull(APP, 1, "a", "c1", place.now_ms()));
        place.fail(after, Fault::Lost);
        let first = send(place, &order("c1")).await;
        if first.is_ok() {
            assert!(after > 0, "it needs a request");
            return;
        }
        assert_eq!(first, Err(HostErrorKind::Unavailable));
        assert_eq!(send(place, &order("c1")).await, Ok(Merging::Merged));
        assert_eq!((state(place).await.summary.state, place.merges()), (PullState::Merged, after + 1));
    }
}

pub async fn a_draft_is_made_ready_and_back(place: &dyn Place) {
    add(place);
    if !can(place, HostCapability::SetDraft) {
        assert_unsupported(place.host().set_draft(APP, 1, true).await);
        return;
    }
    for (is_draft, state) in [(true, PullState::Draft), (true, PullState::Draft), (false, PullState::Open)] {
        let made = place.host().set_draft(APP, 1, is_draft).await.result.unwrap();
        assert_eq!((made.state, made.commit.as_str()), (state, "c1"));
        let read = place.host().details(APP, &[1]).await.result.unwrap().remove(0).summary;
        // On some hosts, a draft is a word in the title.
        assert!(read.title.ends_with("Title 1") && (is_draft || read.title == "Title 1"), "{}", read.title);
        assert_eq!((read.state, &read.title), (state, &made.title));
    }
    let mut closed = pull(APP, 1, "a", "c1", place.now_ms());
    closed.summary.state = PullState::Closed;
    place.put(APP, closed);
    let error = place.host().set_draft(APP, 1, true).await.result.unwrap_err();
    assert_eq!(error.kind, HostErrorKind::Conflict);
}

pub async fn reviewers_are_asked_again(place: &dyn Place) {
    add(place);
    if !can(place, HostCapability::AskReviewers) {
        assert_unsupported(place.host().ask_reviewers(APP, 1, &["ann".into()]).await);
        return;
    }
    place.host().ask_reviewers(APP, 1, &["ann".into(), "bo".into()]).await.result.unwrap();
    assert_eq!(place.asked_reviewers(), ["ann", "bo"]);
}

/// Someone can have pushed more after the merge.
pub async fn only_a_line_without_newer_work_is_deleted(place: &dyn Place) {
    add(place);
    if !can(place, HostCapability::DeleteLine) {
        assert_unsupported(place.host().delete_line(APP, "a", "c1").await);
        return;
    }
    let error = place.host().delete_line(APP, "a", "c0").await.result.unwrap_err();
    assert_eq!(error.kind, HostErrorKind::Outdated);
    place.host().delete_line(APP, "a", "c1").await.result.unwrap();
    place.host().delete_line(APP, "a", "c1").await.result.unwrap();
}
