//! The older parts of long conversations and the rest of many checks, which don't fit into the first answer.

use huxflux_pulls::HostError;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::github_query::{
    Answered, CommitNode, Context, Conversation, Limit, List, Problem, Pull, Queried, Reviewed, SAID, Said,
    WHO,
};

/// For all pull requests of one answer together.
pub(crate) const MOST_MORE_PAGES: usize = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    Checks,
    Comments,
    Reviews,
    Threads,
    /// The comments of the thread with this index.
    Thread(usize),
}

/// One page that is missing.
#[derive(Debug)]
pub(crate) struct Missing {
    /// The name of the pull request in the answer.
    pull: String,
    number: u64,
    what: What,
    thread: Option<String>,
    cursor: String,
}

#[derive(Deserialize)]
pub(crate) struct Page {
    pub(crate) data: Option<PageData>,
    #[serde(default)]
    pub(crate) errors: Vec<Problem>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PageData {
    pub(crate) rate_limit: Option<Limit>,
    repository: Option<WithPull>,
    node: Option<Part>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WithPull {
    pull_request: Option<Part>,
}

impl Queried for Page {
    fn limit(&self) -> Option<&Limit> {
        self.data.as_ref()?.rate_limit.as_ref()
    }

    fn errors(&self) -> &[Problem] {
        &self.errors
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Part {
    commits: Option<List<CommitNode>>,
    reviews: Option<List<Reviewed>>,
    review_threads: Option<List<Conversation>>,
    comments: Option<List<Said>>,
}

impl Pull {
    fn checks(&mut self) -> Option<&mut List<Context>> {
        let commit = self.commits.nodes.iter_mut().flatten().next()?;
        commit.commit.status_check_rollup.as_mut().map(|rollup| &mut rollup.contexts)
    }

    fn missing(&mut self) -> Option<(What, Option<String>, String)> {
        if let Some(cursor) = self.checks().and_then(|checks| checks.rest()) {
            return Some((What::Checks, None, cursor));
        }
        let lists = [
            (What::Comments, self.comments.rest()),
            (What::Reviews, self.reviews.as_ref().and_then(List::rest)),
            (What::Threads, self.review_threads.rest()),
        ];
        if let Some((what, Some(cursor))) = lists.into_iter().find(|(_, cursor)| cursor.is_some()) {
            return Some((what, None, cursor));
        }
        self.review_threads.nodes.iter().enumerate().find_map(|(index, thread)| {
            let thread = thread.as_ref()?;
            Some((What::Thread(index), Some(thread.id.clone()), thread.comments.rest()?))
        })
    }
}

impl Answered {
    pub(crate) fn missing(&mut self) -> Option<Missing> {
        let pulls = self.data.as_mut()?.repository.as_mut()?;
        pulls.iter_mut().find_map(|(name, pull)| {
            let pull = pull.as_mut()?;
            let number = pull.brief.number;
            let (what, thread, cursor) = pull.missing()?;
            Some(Missing { pull: name.clone(), number, what, thread, cursor })
        })
    }

    pub(crate) fn add(&mut self, missing: &Missing, page: Page) -> Result<(), HostError> {
        if let Some(error) = page.errors.first() {
            return Err(error.meaning());
        }
        let pulls = self.data.as_mut().and_then(|data| data.repository.as_mut());
        let Some(pull) = pulls.and_then(|pulls| pulls.get_mut(&missing.pull)?.as_mut()) else {
            return Ok(());
        };
        let part = page.data.and_then(|data| data.node.or(data.repository.and_then(|one| one.pull_request)));
        let part = part.unwrap_or_default();
        match missing.what {
            What::Checks => {
                let more = part.commits.and_then(|commits| commits.all().next());
                let more = more.and_then(|node| node.commit.status_check_rollup).map(|all| all.contexts);
                if let Some(checks) = pull.checks() {
                    checks.append(more);
                }
            }
            What::Comments => pull.comments.prepend(part.comments),
            What::Reviews => {
                if let Some(reviews) = &mut pull.reviews {
                    reviews.prepend(part.reviews);
                }
            }
            What::Threads => pull.review_threads.prepend(part.review_threads),
            What::Thread(index) => {
                if let Some(Some(thread)) = pull.review_threads.nodes.get_mut(index) {
                    thread.comments.prepend(part.comments);
                }
            }
        }
        Ok(())
    }
}

impl Missing {
    pub(crate) fn query(&self, repository: &str) -> Value {
        let (owner, name) = repository.split_once('/').unwrap_or_default();
        let limit = "rateLimit { cost limit remaining resetAt }";
        let said = "pageInfo { hasPreviousPage startCursor } nodes { ...said url isMinimized }";
        let part = match self.what {
            What::Checks => "commits(last: 1) { nodes { commit { oid statusCheckRollup { state
                 contexts(first: 100, after: $cursor) { totalCount pageInfo { hasNextPage endCursor } nodes {
                   __typename
                   ... on CheckRun { name status conclusion detailsUrl
                     checkSuite { workflowRun { workflow { name } } } }
                   ... on StatusContext { context state targetUrl }
                 } } } } } }"
                .into(),
            What::Comments | What::Thread(_) => format!("comments(last: 100, before: $cursor) {{ {said} }}"),
            What::Reviews => "reviews(last: 100, before: $cursor) { pageInfo { hasPreviousPage startCursor }
                 nodes { ...said state url submittedAt } }"
                .into(),
            What::Threads => format!(
                "reviewThreads(last: 50, before: $cursor) {{ pageInfo {{ hasPreviousPage startCursor }}
                 nodes {{ id isResolved path line comments(last: 50) {{ {said} }} }} }}"
            ),
        };
        let fragments = if self.what == What::Checks { String::new() } else { format!("{WHO}{SAID}") };
        if let Some(thread) = &self.thread {
            let query = format!(
                "query($thread: ID!, $cursor: String!) {{ {limit} node(id: $thread) {{ \
                 ... on PullRequestReviewThread {{ {part} }} }} }}{fragments}"
            );
            return json!({ "query": query, "variables": { "thread": thread, "cursor": self.cursor } });
        }
        let query = format!(
            "query($owner: String!, $name: String!, $number: Int!, $cursor: String!) {{ {limit} \
             repository(owner: $owner, name: $name) {{ pullRequest(number: $number) {{ {part} }} }} }}{fragments}"
        );
        let variables = json!({ "owner": owner, "name": name, "number": self.number, "cursor": self.cursor });
        json!({ "query": query, "variables": variables })
    }
}
