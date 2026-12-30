//! What is asked about pull requests, and the form of the answer.

use std::{collections::BTreeMap, fmt::Write};

use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};

/// The cost depends on the number of lists, so 20 pull requests with 30 threads each cost about 7 points.
const FIELDS: &str = "
fragment who on Actor { __typename login }
fragment said on Comment {
  id body createdAt authorAssociation viewerDidAuthor author { ...who }
}
fragment all on PullRequest {
  number url title state isDraft headRefName headRefOid baseRefName createdAt updatedAt closedAt
  mergeable mergeStateStatus reviewDecision
  author { ...who }
  headRepository { nameWithOwner }
  commits(last: 1) { nodes { commit { oid statusCheckRollup { state contexts(first: 100) { totalCount nodes {
    __typename
    ... on CheckRun { name status conclusion detailsUrl checkSuite { workflowRun { workflow { name } } } }
    ... on StatusContext { context state targetUrl }
  } } } } } }
  reviews(last: 50) { nodes { ...said state url submittedAt } }
  reviewThreads(last: 30) { nodes { id isResolved path line comments(last: 20) { nodes {
    ...said url isMinimized
  } } } }
  comments(last: 50) { nodes { ...said url isMinimized } }
}";

pub(crate) fn query(repository: &str, numbers: &[u64]) -> Value {
    let (owner, name) = repository.split_once('/').unwrap_or_default();
    let mut pulls = String::new();
    for number in numbers {
        _ = write!(pulls, " p{number}: pullRequest(number: {number}) {{ ...all }}");
    }
    let query = format!(
        "query($owner: String!, $name: String!) {{ rateLimit {{ cost limit remaining resetAt }} \
         repository(owner: $owner, name: $name) {{{pulls} }} }}{FIELDS}"
    );
    json!({ "query": query, "variables": { "owner": owner, "name": name } })
}

#[derive(Deserialize)]
pub(crate) struct Answered {
    pub(crate) data: Option<Data>,
    #[serde(default)]
    pub(crate) errors: Vec<Problem>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Data {
    pub(crate) rate_limit: Option<Limit>,
    pub(crate) repository: Option<BTreeMap<String, Option<Pull>>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Limit {
    pub(crate) cost: u32,
    #[serde(rename = "limit")]
    pub(crate) size: u32,
    pub(crate) remaining: u32,
    pub(crate) reset_at: Timestamp,
}

#[derive(Deserialize)]
pub(crate) struct Problem {
    #[serde(rename = "type", default)]
    pub(crate) kind: String,
    #[serde(default)]
    pub(crate) message: String,
    #[serde(default)]
    pub(crate) path: Vec<Value>,
}

#[derive(Deserialize)]
pub(crate) struct List<T> {
    #[serde(rename = "totalCount", default)]
    pub(crate) total: usize,
    // Without the right to read one, GitHub sends nothing in its place.
    pub(crate) nodes: Vec<Option<T>>,
}

impl<T> List<T> {
    pub(crate) fn all(self) -> impl Iterator<Item = T> {
        self.nodes.into_iter().flatten()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Pull {
    pub(crate) number: u64,
    pub(crate) url: String,
    pub(crate) title: String,
    pub(crate) state: String,
    pub(crate) is_draft: bool,
    pub(crate) head_ref_name: String,
    pub(crate) head_ref_oid: String,
    pub(crate) base_ref_name: String,
    pub(crate) created_at: Timestamp,
    pub(crate) updated_at: Timestamp,
    pub(crate) closed_at: Option<Timestamp>,
    pub(crate) mergeable: String,
    pub(crate) merge_state_status: String,
    pub(crate) review_decision: Option<String>,
    pub(crate) author: Option<Actor>,
    pub(crate) head_repository: Option<Repository>,
    pub(crate) commits: List<CommitNode>,
    pub(crate) reviews: Option<List<Reviewed>>,
    pub(crate) review_threads: List<Conversation>,
    pub(crate) comments: List<Said>,
}

#[derive(Deserialize)]
pub(crate) struct Actor {
    #[serde(rename = "__typename")]
    pub(crate) kind: String,
    pub(crate) login: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Repository {
    pub(crate) name_with_owner: String,
}

#[derive(Deserialize)]
pub(crate) struct CommitNode {
    pub(crate) commit: Commit,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Commit {
    pub(crate) oid: String,
    pub(crate) status_check_rollup: Option<Rollup>,
}

#[derive(Deserialize)]
pub(crate) struct Rollup {
    pub(crate) state: String,
    pub(crate) contexts: List<Context>,
}

#[derive(Deserialize)]
#[serde(tag = "__typename", rename_all_fields = "camelCase")]
pub(crate) enum Context {
    CheckRun {
        name: String,
        status: String,
        conclusion: Option<String>,
        details_url: Option<String>,
        check_suite: Option<Suite>,
    },
    #[serde(rename = "StatusContext")]
    Status { context: String, state: String, target_url: Option<String> },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Suite {
    pub(crate) workflow_run: Option<Run>,
}

#[derive(Deserialize)]
pub(crate) struct Run {
    pub(crate) workflow: Workflow,
}

#[derive(Deserialize)]
pub(crate) struct Workflow {
    pub(crate) name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Said {
    pub(crate) id: String,
    pub(crate) body: String,
    pub(crate) created_at: Timestamp,
    pub(crate) author_association: String,
    pub(crate) viewer_did_author: bool,
    pub(crate) author: Option<Actor>,
    pub(crate) url: String,
    /// Hidden by someone, for example as spam.
    #[serde(default)]
    pub(crate) is_minimized: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Reviewed {
    #[serde(flatten)]
    pub(crate) said: Said,
    pub(crate) state: String,
    pub(crate) submitted_at: Option<Timestamp>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Conversation {
    pub(crate) id: String,
    pub(crate) is_resolved: bool,
    pub(crate) path: Option<String>,
    pub(crate) line: Option<u32>,
    pub(crate) comments: List<Said>,
}
