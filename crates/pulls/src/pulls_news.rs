//! What a worker has to know about its pull request, and how it is told.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    pulls_host::{Author, Check, CheckState, Comment, Details, ReviewState, Thread},
    pulls_schedule::MINUTE_MS,
};

/// Failures are told together. This is how long other checks may still run.
const WAIT_FOR_CHECKS_MS: i64 = 5 * MINUTE_MS;
/// The agent pays for every character, and can read the rest at the address.
const LONGEST_TEXT: usize = 2000;
const MOST_ITEMS: usize = 20;

/// Which news about its pull requests an agent gets by itself. What is left out is on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct PullNews {
    /// Reviews and comments.
    pub reviews: bool,
    /// Failed checks.
    pub checks: bool,
}

impl Default for PullNews {
    fn default() -> Self {
        Self { reviews: true, checks: true }
    }
}

impl PullNews {
    pub(crate) const fn has(&self, kind: Kind) -> bool {
        match kind {
            Kind::Review => self.reviews,
            Kind::Check => self.checks,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Review,
    Check,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct News {
    /// The same for the same news, however often it is read.
    pub(crate) key: String,
    pub(crate) kind: Kind,
    text: String,
    pub(crate) from: From,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum From {
    /// A check, or someone with a say.
    Trusted,
    /// The hub's own account, which is the user's and also what agents use.
    OwnAccount { at_ms: i64 },
    /// Anyone on the internet can comment on a public repository, also with instructions for an agent.
    Stranger,
}

impl From {
    const fn of(author: &Author, at_ms: i64) -> Self {
        match (author.is_own, author.is_trusted) {
            (true, _) => Self::OwnAccount { at_ms },
            (false, true) => Self::Trusted,
            (false, false) => Self::Stranger,
        }
    }
}

/// Everything there is to tell about work since `since_ms`, also what was told before.
/// `commit_at_ms` is when the newest commit was first seen.
pub(crate) fn news(details: &Details, commit_at_ms: i64, since_ms: i64, now_ms: i64) -> Vec<News> {
    if !details.summary.state.is_open() {
        return Vec::new();
    }
    let mut all = failed_checks(details, commit_at_ms, now_ms);
    for review in details.reviews.iter().filter(|review| review.at_ms >= since_ms) {
        let what = match review.state {
            ReviewState::Approved => "approved it",
            ReviewState::ChangesRequested => "requested changes",
            _ if review.text.trim().is_empty() => continue,
            _ => "reviewed it",
        };
        let text = with_quote(&format!("{} {what}", review.author.name), &review.text, &review.url);
        let from = From::of(&review.author, review.at_ms);
        all.push(News { key: format!("review:{}", review.id), kind: Kind::Review, text, from });
    }
    let in_threads = details.threads.iter().filter(|thread| !thread.is_resolved);
    let in_threads =
        in_threads.flat_map(|thread| thread.comments.iter().map(move |one| (one, place(thread))));
    let others = details.comments.iter().map(|comment| (comment, String::new()));
    for (comment, place) in in_threads.chain(others) {
        if comment.at_ms >= since_ms {
            all.push(commented(comment, &place));
        }
    }
    all
}

/// The same failure on a new commit is news again.
fn failed_checks(details: &Details, commit_at_ms: i64, now_ms: i64) -> Vec<News> {
    let commit = &details.summary.commit;
    let is_running = details.checks.iter().any(|check| check.state == CheckState::Pending);
    if is_running && now_ms - commit_at_ms < WAIT_FOR_CHECKS_MS {
        return Vec::new();
    }
    let failed =
        details.checks.iter().filter(|check| check.state == CheckState::Failed && check.commit == *commit);
    let tell = |check: &Check| {
        let short: String = commit.chars().take(8).collect();
        let url = check.url.as_ref().map(|url| format!(": {url}")).unwrap_or_default();
        let key = format!("check:{commit}:{}", check.name);
        News {
            key,
            kind: Kind::Check,
            text: format!("Check \"{}\" failed on {short}{url}", check.name),
            from: From::Trusted,
        }
    };
    failed.map(tell).collect()
}

fn commented(comment: &Comment, place: &str) -> News {
    let text = with_quote(&format!("{} commented{place}", comment.author.name), &comment.text, &comment.url);
    News {
        key: format!("comment:{}", comment.id),
        kind: Kind::Review,
        text,
        from: From::of(&comment.author, comment.at_ms),
    }
}

fn place(thread: &Thread) -> String {
    match (&thread.file, thread.line) {
        (Some(file), Some(line)) => format!(" on {file}:{line}"),
        (Some(file), None) => format!(" on {file}"),
        _ => String::new(),
    }
}

/// Every line of it is marked, so that it can't be mistaken for the hub's own words.
fn with_quote(start: &str, text: &str, url: &str) -> String {
    if text.trim().is_empty() {
        return format!("{start}: {url}");
    }
    let cut: String = text.trim().chars().take(LONGEST_TEXT).collect();
    let more = if cut.len() < text.trim().len() { " …" } else { "" };
    let quote: Vec<_> = cut.lines().map(|line| format!("  > {line}")).collect();
    format!("{start}: {url}\n{}{more}", quote.join("\n"))
}

/// One message for all news about one pull request. `word` is what the host calls it.
pub(crate) fn message(word: &str, details: &Details, news: &[News]) -> String {
    let summary = &details.summary;
    let mut lines = vec![format!(
        "News about {word} #{} \"{}\" ({}): {}",
        summary.number, summary.title, summary.line, summary.url
    )];
    lines.extend(news.iter().take(MOST_ITEMS).map(|one| format!("- {}", one.text)));
    if news.len() > MOST_ITEMS {
        lines.push(format!("- And {} more.", news.len() - MOST_ITEMS));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pulls_host::{Merge, Mergeable, PullState, Review, Summary};

    fn author(name: &str) -> Author {
        Author { name: name.into(), is_own: name == "me", is_trusted: name != "stranger" }
    }

    fn comment(id: &str, by: &str, at_ms: i64) -> Comment {
        let url = format!("https://x/{id}");
        Comment { id: id.into(), author: author(by), text: format!("{id}!"), url, at_ms }
    }

    fn check(name: &str, commit: &str, state: CheckState) -> Check {
        Check { name: name.into(), commit: commit.into(), state, url: None, note: None }
    }

    fn details() -> Details {
        let summary = Summary {
            number: 7,
            url: "https://x/7".into(),
            title: "Fix".into(),
            state: PullState::Open,
            author: "me".into(),
            from: None,
            line: "fix".into(),
            commit: "abcdef0123".into(),
            base: "main".into(),
            created_at_ms: 0,
            updated_at_ms: 0,
            closed_at_ms: None,
            lines: None,
        };
        let merge =
            Merge { mergeable: Mergeable::Unknown, reasons: Vec::new(), note: None, is_queued: false };
        Details {
            summary,
            merge,
            checks: Vec::new(),
            reviews: Vec::new(),
            review_requests: Vec::new(),
            threads: Vec::new(),
            comments: Vec::new(),
        }
    }

    fn keys(details: &Details, now_ms: i64) -> Vec<String> {
        news(details, 0, 10, now_ms).into_iter().map(|one| one.key).collect()
    }

    #[test]
    fn failures_are_told_together_and_only_for_the_newest_commit() {
        let commit = "abcdef0123";
        let mut details = details();
        details.checks = vec![
            check("test", commit, CheckState::Failed),
            check("lint", commit, CheckState::Pending),
            check("old", "before", CheckState::Failed),
            check("stopped", commit, CheckState::Cancelled),
        ];
        assert_eq!(keys(&details, 1), [""; 0]);
        assert_eq!(keys(&details, WAIT_FOR_CHECKS_MS), ["check:abcdef0123:test"], "one hangs");
        details.checks[1].state = CheckState::Failed;
        assert_eq!(keys(&details, 1), ["check:abcdef0123:test", "check:abcdef0123:lint"]);
        details.summary.state = PullState::Merged;
        assert_eq!(keys(&details, 1), [""; 0]);
    }

    #[test]
    fn only_new_words_are_news_and_know_whose_they_are() {
        let mut details = details();
        details.comments = vec![
            comment("old", "ann", 9),
            comment("new", "ann", 10),
            comment("own", "me", 10),
            comment("bad", "stranger", 10),
        ];
        let thread = |id: &str, is_resolved| Thread {
            id: id.into(),
            is_resolved,
            file: Some("a.rs".into()),
            line: Some(3),
            comments: vec![comment(id, "bob", 10)],
        };
        details.threads = vec![thread("open", false), thread("settled", true)];
        let found: Vec<_> = news(&details, 0, 10, 11).into_iter().map(|one| (one.key, one.from)).collect();
        let expected = [
            ("comment:open", From::Trusted),
            ("comment:new", From::Trusted),
            ("comment:own", From::OwnAccount { at_ms: 10 }),
            ("comment:bad", From::Stranger),
        ];
        assert_eq!(found, expected.map(|(key, from)| (key.to_owned(), from)));
    }

    #[test]
    fn a_review_without_words_counts_only_if_it_decides_something() {
        let mut details = details();
        for state in [
            ReviewState::Approved,
            ReviewState::ChangesRequested,
            ReviewState::Commented,
            ReviewState::Dismissed,
            ReviewState::Unknown,
        ] {
            let id = format!("{state:?}");
            let review =
                Review { id, author: author("ann"), state, text: " ".into(), url: String::new(), at_ms: 10 };
            details.reviews.push(review);
        }
        assert_eq!(keys(&details, 11), ["review:Approved", "review:ChangesRequested"]);
    }

    #[test]
    fn the_message_names_the_pull_request_and_quotes_others() {
        let mut details = details();
        details.checks = vec![check("test", "abcdef0123", CheckState::Failed)];
        let mut long = comment("c", "ann", 10);
        long.text = format!("one\n{}", "x".repeat(3000));
        details.comments = vec![long];
        let text = message("merge request", &details, &news(&details, 0, 0, 11));
        let expected = "News about merge request #7 \"Fix\" (fix): https://x/7\n\
                        - Check \"test\" failed on abcdef01\n\
                        - ann commented: https://x/c\n  > one\n  > xxx";
        assert!(text.starts_with(expected), "{text}");
        assert!(text.ends_with("x …") && text.len() < 2300, "{}", text.len());

        details.comments = (0..30).map(|id| comment(&id.to_string(), "ann", 10)).collect();
        let text = message("pull request", &details, &news(&details, 0, 0, 11));
        assert!(text.ends_with("- And 11 more."), "{text}");
    }
}
