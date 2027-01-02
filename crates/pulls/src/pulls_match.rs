//! Which pull requests are a worker's, judged only by what it published.

use crate::pulls_host::Summary;

/// What one worker sent to one line of one repository.
#[derive(Clone, Debug)]
pub(crate) struct Published {
    pub(crate) repository: String,
    pub(crate) line: Option<String>,
    /// Oldest first.
    pub(crate) commits: Vec<String>,
    pub(crate) first_at_ms: i64,
    pub(crate) last_at_ms: i64,
}

/// Since when the pull request is about this work, or `None` if it isn't. `all` are the others that are known.
pub(crate) fn worked_on_since(pull: &Summary, all: &[Summary], work: &[Published]) -> Option<i64> {
    work.iter().filter(|one| is_about(pull, all, one)).map(|one| one.first_at_ms).min()
}

/// When work was last published that has no pull request yet.
pub(crate) fn waiting_since(all: &[Summary], work: &[Published]) -> Option<i64> {
    let has_one = |one: &Published| {
        all.iter().filter(|pull| is_about(pull, all, one)).any(|pull| {
            let is_later = pull.closed_at_ms.is_none_or(|closed| closed >= one.last_at_ms);
            is_later || one.commits.last() == Some(&pull.commit)
        })
    };
    work.iter().filter(|one| !has_one(one)).map(|one| one.last_at_ms).max()
}

fn is_about(pull: &Summary, all: &[Summary], one: &Published) -> bool {
    one.commits.contains(&pull.commit) || is_on_line(pull, all, one)
}

/// A line's name can be used again after a merge, by anyone. So the name alone is not enough.
fn is_on_line(pull: &Summary, all: &[Summary], one: &Published) -> bool {
    let has_line =
        |pull: &Summary| one.line.as_ref() == Some(&pull.line) && pull.from.as_ref() == Some(&one.repository);
    let was_closed_before = pull.closed_at_ms.is_some_and(|closed| closed < one.first_at_ms);
    let is_reused = || {
        all.iter().any(|other| {
            let closed = other.closed_at_ms.unwrap_or(i64::MAX);
            other.number != pull.number
                && has_line(other)
                && (one.last_at_ms < closed && closed <= pull.created_at_ms)
        })
    };
    has_line(pull) && !was_closed_before && !is_reused()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pulls_host::PullState;

    fn pull(number: u64, line: &str, commit: &str, from_ms: i64, closed_at_ms: Option<i64>) -> Summary {
        Summary {
            number,
            url: String::new(),
            title: String::new(),
            state: if closed_at_ms.is_some() { PullState::Merged } else { PullState::Open },
            author: String::new(),
            from: Some("me/app".into()),
            line: line.into(),
            commit: commit.into(),
            base: "main".into(),
            created_at_ms: from_ms,
            updated_at_ms: from_ms,
            closed_at_ms,
            lines: None,
        }
    }

    fn work(line: Option<&str>, commits: &[&str], first_at_ms: i64, last_at_ms: i64) -> Published {
        Published {
            repository: "me/app".into(),
            line: line.map(Into::into),
            commits: commits.iter().map(ToString::to_string).collect(),
            first_at_ms,
            last_at_ms,
        }
    }

    fn found(all: &[Summary], work: &[Published]) -> Vec<u64> {
        let is_found = |pull: &&Summary| worked_on_since(pull, all, work).is_some();
        all.iter().filter(is_found).map(|pull| pull.number).collect()
    }

    #[test]
    fn every_line_of_a_split_or_a_stack_counts() {
        let all = [
            pull(1, "a", "1", 20, None),
            pull(2, "b", "2", 20, None),
            pull(3, "c", "3", 20, None),
            pull(4, "others", "4", 20, None),
        ];
        let mine = [work(Some("a"), &["1"], 10, 10), work(Some("b"), &["2"], 11, 11)];
        assert_eq!(found(&all, &mine), [1, 2]);
        assert_eq!(worked_on_since(&all[1], &all, &mine), Some(11));
    }

    #[test]
    fn a_line_still_counts_after_someone_else_adds_to_it() {
        let all = [pull(1, "a", "theirs", 20, None)];
        assert_eq!(found(&all, &[work(Some("a"), &["mine"], 10, 10)]), [1]);
    }

    #[test]
    fn commits_are_enough_without_a_line_or_after_it_was_renamed() {
        let all = [pull(1, "renamed", "1", 20, None)];
        assert_eq!(found(&all, &[work(None, &["1"], 10, 10)]), [1]);
        assert_eq!(found(&all, &[work(Some("old"), &["0", "1"], 10, 10)]), [1]);
        assert_eq!(found(&all, &[work(None, &["2"], 10, 10)]), [0; 0]);
    }

    #[test]
    fn the_same_line_in_another_repository_is_another_line() {
        let mut fork = pull(1, "a", "x", 20, None);
        fork.from = Some("other/app".into());
        let mut gone = pull(2, "a", "x", 20, None);
        gone.from = None;
        assert_eq!(found(&[fork, gone], &[work(Some("a"), &["1"], 10, 10)]), [0; 0]);
    }

    #[test]
    fn an_old_one_does_not_count_because_its_line_had_the_same_name() {
        let all = [pull(1, "a", "old", 1, Some(5)), pull(2, "a", "new", 20, None)];
        assert_eq!(found(&all, &[work(Some("a"), &["1"], 10, 10)]), [2]);
    }

    #[test]
    fn a_line_that_others_use_again_after_the_merge_does_not_count() {
        let all = [pull(1, "a", "1", 12, Some(15)), pull(2, "a", "theirs", 20, None)];
        assert_eq!(found(&all, &[work(Some("a"), &["1"], 10, 10)]), [1]);
        // Now the worker uses it again itself.
        assert_eq!(found(&all, &[work(Some("a"), &["1", "2"], 10, 21)]), [1, 2]);
    }

    #[test]
    fn work_waits_until_it_has_one_that_was_open_then() {
        let one = [work(Some("a"), &["1"], 10, 10)];
        assert_eq!(waiting_since(&[], &one), Some(10));
        assert_eq!(waiting_since(&[pull(1, "a", "x", 5, None)], &one), None);
        let merged = [pull(1, "a", "1", 12, Some(15))];
        assert_eq!(waiting_since(&merged, &one), None);
        assert_eq!(waiting_since(&merged, &[work(Some("a"), &["1", "2"], 10, 20)]), Some(20));
        // Merged before the hub heard about the work.
        assert_eq!(waiting_since(&merged, &[work(Some("a"), &["1"], 30, 30)]), None);
    }
}
