//! Reading. What goes wrong, opening and merging have files of their own.

use std::time::Duration;

use huxflux_pulls::{
    CheckState, Details, HostErrorKind, Mergeable, PullState, Reason, ReviewState, Summary, Thread,
};

use crate::{Place, asked, author, check, comment, merge, pull, review};
pub use crate::{suite_errors::*, suite_merge::*, suite_open::*};

const APP: &str = "me/app";
const MINUTE: Duration = Duration::from_mins(1);

fn numbers(pulls: &[Summary]) -> Vec<u64> {
    let mut numbers: Vec<_> = pulls.iter().map(|pull| pull.number).collect();
    numbers.sort_unstable();
    numbers
}

async fn details(place: &dyn Place, number: u64) -> Details {
    let found = place.host().details(APP, &[number]).await.result.unwrap();
    found.into_iter().next().unwrap()
}

pub async fn a_repository_tells_its_new_name_and_its_parent(place: &dyn Place) {
    place.add("them/app", None);
    place.add("me/old", None);
    place.rename("me/old", "me/new");
    place.add("me/copy", Some("them/app"));
    let find = async |name: &'static str| place.host().repository(name).await.result;
    let found = find("me/old").await.unwrap();
    assert_eq!((found.name.as_str(), found.parent, found.main_line.as_str()), ("me/new", None, "main"));
    assert_eq!(find("me/copy").await.unwrap().parent.as_deref(), Some("them/app"));
    assert_eq!(find("me/none").await.unwrap_err().kind, HostErrorKind::NotFound);
}

pub async fn a_renamed_repository_is_still_read(place: &dyn Place) {
    place.add("me/old", None);
    place.put("me/old", pull("me/old", 1, "a", "c1", place.now_ms()));
    place.rename("me/old", "me/new");
    let found = place.host().changes("me/old", None).await.result.unwrap();
    assert_eq!(numbers(&found.pulls), [1]);
    assert_eq!(found.pulls[0].from.as_deref(), Some("me/new"), "or it wouldn't match what was published");
}

pub async fn only_what_changed_is_returned(place: &dyn Place) {
    place.add(APP, None);
    for number in 1..=3 {
        place.put(APP, pull(APP, number, "a", "c1", place.now_ms()));
        place.pass(MINUTE);
    }
    let first = place.host().changes(APP, None).await.result.unwrap();
    assert_eq!(numbers(&first.pulls), [1, 2, 3]);
    place.requests();
    let same = place.host().changes(APP, Some(&first.cursor)).await.result.unwrap();
    assert!(same.is_complete && place.requests() == 1, "to learn that nothing changed takes one request");
    assert_eq!(numbers(&same.pulls), [0; 0]);

    // Twice in the same moment, because hosts cut their times.
    for commit in ["c2", "c3"] {
        let mut changed = pull(APP, 1, "a", commit, place.now_ms());
        changed.merge = merge(Mergeable::Yes, &[]);
        place.put(APP, changed);
        let next = place.host().changes(APP, Some(&same.cursor)).await.result.unwrap();
        let found = next.pulls.iter().find(|pull| pull.number == 1).unwrap();
        assert_eq!((found.commit.as_str(), next.is_complete), (commit, true));
        assert!(!numbers(&next.pulls).contains(&2));
    }
}

pub async fn more_changes_than_it_reads_are_not_hidden(place: &dyn Place) {
    place.add(APP, None);
    place.put(APP, pull(APP, 1, "a", "c1", place.now_ms()));
    let first = place.host().changes(APP, None).await.result.unwrap();
    for last in [120, 720] {
        place.pass(MINUTE);
        let some = last / 6 * 5;
        (last - some + 1..=last).for_each(|number| {
            place.put(APP, pull(APP, number, "a", "c1", place.now_ms()));
        });
        let next = place.host().changes(APP, Some(&first.cursor)).await.result.unwrap();
        let found = numbers(&next.pulls);
        let has_all = (last - some + 1..=last).all(|number| found.contains(&number));
        assert!(has_all || !next.is_complete, "{} of {some}", found.len());
    }
}

pub async fn a_cursor_from_something_else_starts_again(place: &dyn Place) {
    place.add(APP, None);
    place.put(APP, pull(APP, 1, "a", "c1", place.now_ms()));
    for cursor in ["?", "", "1 2 3"] {
        let found = place.host().changes(APP, Some(cursor)).await.result.unwrap();
        assert_eq!(numbers(&found.pulls), [1], "{cursor:?}");
    }
}

pub async fn both_ways_of_reading_agree(place: &dyn Place) {
    place.add(APP, None);
    place.add("you/app", Some(APP));
    let mut expected = Vec::new();
    for (number, state) in
        (1..).zip([PullState::Open, PullState::Draft, PullState::Merged, PullState::Closed])
    {
        let mut one = pull(APP, number, "fix/a", "c1", place.now_ms());
        one.summary.state = state;
        one.summary.from = Some(if number == 1 { APP } else { "you/app" }.into());
        one.summary.closed_at_ms = (!state.is_open()).then_some(place.now_ms());
        place.put(APP, one.clone());
        expected.push(one.summary);
    }
    let mut listed = place.host().changes(APP, None).await.result.unwrap().pulls;
    listed.sort_by_key(|pull| pull.number);
    let read = place.host().details(APP, &[1, 2, 3, 4]).await.result.unwrap();
    let mut read: Vec<_> = read.into_iter().map(|details| details.summary).collect();
    read.sort_by_key(|pull| pull.number);
    // Lists don't always have them.
    read.iter_mut().chain(&mut listed).for_each(|pull| pull.lines = None);
    assert_eq!(read, listed);
    for (one, expected) in listed.iter_mut().zip(&expected) {
        let page = place.host().recognise_pull(&one.url);
        assert_eq!(page, Some((APP.into(), one.number)), "{} is its page", one.url);
        one.url.clear();
        one.author = one.author.to_lowercase();
        assert_eq!(one, expected);
    }
}

pub async fn missing_ones_are_left_out(place: &dyn Place) {
    place.add(APP, None);
    place.put(APP, pull(APP, 1, "a", "c1", place.now_ms()));
    let found = place.host().details(APP, &[1, 99]).await.result.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(place.host().details(APP, &[99]).await.result.unwrap(), []);
    // That would look as if they were all deleted.
    let missing = place.host().details("me/none", &[1]).await.result.unwrap_err();
    assert_eq!(missing.kind, HostErrorKind::NotFound);
}

pub async fn a_renamed_line_is_followed(place: &dyn Place) {
    place.add(APP, None);
    place.put(APP, pull(APP, 1, "before", "c1", place.now_ms()));
    let first = place.host().changes(APP, None).await.result.unwrap();
    place.pass(MINUTE);
    place.put(APP, pull(APP, 1, "after/it", "c1", place.now_ms()));
    let next = place.host().changes(APP, Some(&first.cursor)).await.result.unwrap();
    assert_eq!(next.pulls[0].line, "after/it");
    assert_eq!(details(place, 1).await.summary.line, "after/it");
}

pub async fn checks_belong_to_the_newest_commit(place: &dyn Place) {
    use CheckState::{Cancelled, Failed, Passed, Pending, Skipped};
    place.add(APP, None);
    let states = [Pending, Passed, Failed, Cancelled, Skipped];
    let mut one = pull(APP, 1, "a", "c1", place.now_ms());
    one.checks = states.iter().map(|state| check(&format!("{state:?}"), "c1", *state)).collect();
    place.put(APP, one.clone());
    let read = details(place, 1).await;
    assert_eq!(read.checks.iter().map(|check| check.state).collect::<Vec<_>>(), states);
    for (check, state) in read.checks.iter().zip(states) {
        assert!(check.name.contains(&format!("{state:?}")) && check.commit == "c1", "{check:?}");
        assert!(check.url.is_some());
    }

    one.summary.commit = "c2".into();
    one.checks.clear();
    place.put(APP, one);
    let read = details(place, 1).await;
    assert!(read.checks.iter().all(|check| check.commit != "c2"), "nothing ran for it yet");
}

pub async fn it_says_who_has_a_say(place: &dyn Place) {
    place.add(APP, None);
    let mut one = pull(APP, 1, "a", "c1", place.now_ms());
    let authors = [author("me", true), author("ann", true), author("bo", false)];
    one.comments =
        authors.iter().map(|by| comment(&format!("c-{}", by.name), by.clone(), place.now_ms())).collect();
    place.put(APP, one);
    let read = details(place, 1).await.comments;
    assert_eq!(read.iter().map(|one| one.author.clone()).collect::<Vec<_>>(), authors);
    assert_eq!((read[1].text.as_str(), read[1].at_ms), ("about c-ann", place.now_ms()));
    assert!(read[1].url.starts_with("http"), "{}", read[1].url);
}

pub async fn reviews_and_threads_are_read(place: &dyn Place) {
    place.add(APP, None);
    let mut one = pull(APP, 1, "a", "c1", place.now_ms());
    let at_ms = place.now_ms();
    one.reviews =
        vec![review("ann", ReviewState::Approved, at_ms), review("bo", ReviewState::ChangesRequested, at_ms)];
    let thread = |id: &str, is_resolved| Thread {
        id: id.into(),
        is_resolved,
        file: Some("src/a.rs".into()),
        line: Some(7),
        comments: vec![comment(id, author("ann", true), at_ms), comment("reply", author("me", true), at_ms)],
    };
    one.threads = vec![thread("open", false), thread("settled", true)];
    place.put(APP, one);
    let read = details(place, 1).await;
    let mut reviews: Vec<_> =
        read.reviews.iter().map(|one| (one.author.name.as_str(), one.state, one.at_ms)).collect();
    reviews.sort_unstable_by_key(|one| one.0);
    let expected = [("ann", ReviewState::Approved, at_ms), ("bo", ReviewState::ChangesRequested, at_ms)];
    assert_eq!(reviews, expected);
    assert_eq!(read.comments, [], "they are in the threads");
    for (thread, (says, is_resolved)) in
        read.threads.iter().zip([("about open", false), ("about settled", true)])
    {
        assert_eq!((thread.file.as_deref(), thread.line), (Some("src/a.rs"), Some(7)));
        assert_eq!((thread.comments[0].text.as_str(), thread.is_resolved), (says, is_resolved));
        assert_eq!(thread.comments.len(), 2);
    }
    // The hub tells an agent once about each ID.
    let again = details(place, 1).await;
    assert_eq!((again.reviews, again.threads), (read.reviews, read.threads));
}

pub async fn it_says_who_still_has_to_review(place: &dyn Place) {
    place.add(APP, None);
    let mut one = pull(APP, 1, "a", "c1", place.now_ms());
    one.reviews = vec![review("ann", ReviewState::Approved, place.now_ms())];
    one.review_requests = vec![asked("bo"), asked("me")];
    place.put(APP, one.clone());
    assert_eq!(details(place, 1).await.review_requests, one.review_requests);
    one.review_requests.clear();
    place.pass(MINUTE);
    one.summary.updated_at_ms = place.now_ms();
    place.put(APP, one);
    assert_eq!(details(place, 1).await.review_requests, []);
}

pub async fn it_says_why_it_cannot_be_merged(place: &dyn Place) {
    use Reason::{ChangesRequested, ChecksFailing, ChecksPending, Conflicts, ReviewNeeded};
    place.add(APP, None);
    let reasons = [Conflicts, ReviewNeeded, ChangesRequested, ChecksFailing, ChecksPending];
    for (number, reason) in (2..).zip(reasons) {
        let mut one = pull(APP, number, "a", "c1", place.now_ms());
        one.merge = merge(Mergeable::No, &[reason]);
        let state = if reason == ChecksFailing { CheckState::Failed } else { CheckState::Pending };
        one.checks = vec![check("test", "c1", state)];
        place.put(APP, one);
        let read = details(place, number).await.merge;
        assert_eq!((read.mergeable, read.reasons), (Mergeable::No, vec![reason]));
    }
    let mut unknown = pull(APP, 1, "a", "c1", place.now_ms());
    unknown.merge = merge(Mergeable::Unknown, &[]);
    place.put(APP, unknown);
    let read = details(place, 1).await.merge;
    assert_eq!((read.mergeable, read.reasons), (Mergeable::Unknown, Vec::new()));
}

/// Pass a function that makes a [`Place`](crate::Place). Each test gets a new one.
#[macro_export]
macro_rules! code_host_suite {
    ($place:path) => {
        $crate::code_host_suite! { $place:
            a_repository_tells_its_new_name_and_its_parent
            a_renamed_repository_is_still_read
            only_what_changed_is_returned
            more_changes_than_it_reads_are_not_hidden
            a_cursor_from_something_else_starts_again
            both_ways_of_reading_agree
            missing_ones_are_left_out
            a_renamed_line_is_followed
            checks_belong_to_the_newest_commit
            it_says_who_has_a_say
            reviews_and_threads_are_read
            it_says_who_still_has_to_review
            it_says_why_it_cannot_be_merged
            it_is_opened_once
            a_lost_answer_opens_no_second_one
            work_from_a_fork_is_opened_where_it_came_from
            a_refusal_says_why
            one_that_is_ready_is_merged
            only_the_commit_that_was_seen_is_merged
            an_ordinary_merge_skips_nothing
            requirements_are_skipped_only_if_the_order_says_so
            a_lost_answer_merges_nothing_twice
            a_draft_is_made_ready_and_back
            reviewers_are_asked_again
            only_a_line_without_newer_work_is_deleted
            it_waits_as_long_as_it_is_told
            every_problem_has_its_kind
            an_error_loses_no_change
        }
    };
    ($place:path: $($name:ident)*) => {
        $(
            #[tokio::test]
            async fn $name() {
                $crate::suite::$name(&$place().await).await;
            }
        )*
    };
}
