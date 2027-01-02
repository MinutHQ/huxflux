//! Drafts and lines: small changes that only the newer of GitHub's two interfaces can make.

use huxflux_pulls::{HostError, HostErrorKind, Summary};
use serde::{
    Deserialize,
    de::{DeserializeOwned, IgnoredAny},
};
use serde_json::{Value, json};

use crate::github_query::{BRIEF, Brief, Limit, Problem, Queried, WHO};

const LIMIT: &str = "rateLimit { cost limit remaining resetAt }";
/// To say that a line isn't to be there any more.
const NOTHING: &str = "0000000000000000000000000000000000000000";

#[derive(Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
pub(crate) struct Found<T> {
    pub(crate) data: Option<T>,
    #[serde(default)]
    pub(crate) errors: Vec<Problem>,
}

/// The part of an answer that says what it cost. Changes don't have it.
pub(crate) trait Counted {
    fn cost(&self) -> Option<&Limit> {
        None
    }
}

impl Counted for IgnoredAny {}

impl Counted for Drafted {}

impl<T> Counted for Asked<T> {
    fn cost(&self) -> Option<&Limit> {
        self.rate_limit.as_ref()
    }
}

impl<T: Counted + DeserializeOwned> Queried for Found<T> {
    fn limit(&self) -> Option<&Limit> {
        self.data.as_ref()?.cost()
    }

    fn errors(&self) -> &[Problem] {
        &self.errors
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Asked<T> {
    pub(crate) rate_limit: Option<Limit>,
    pub(crate) repository: Option<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WithPull {
    pub(crate) pull_request: Option<Named>,
}

#[derive(Deserialize)]
pub(crate) struct Named {
    pub(crate) id: String,
    #[serde(flatten)]
    pub(crate) brief: Brief,
}

/// The answer to a change, under the name of the change.
#[derive(Deserialize)]
pub(crate) struct Drafted {
    pub(crate) done: Option<WithPull>,
}

#[derive(Deserialize)]
pub(crate) struct WithLine {
    pub(crate) id: String,
    #[serde(rename = "ref")]
    pub(crate) line: Option<Line>,
}

#[derive(Deserialize)]
pub(crate) struct Line {
    pub(crate) target: Option<Target>,
}

#[derive(Deserialize)]
pub(crate) struct Target {
    pub(crate) oid: String,
}

fn names(repository: &str) -> (&str, &str) {
    repository.split_once('/').unwrap_or_default()
}

pub(crate) fn pull_query(repository: &str, number: u64) -> Value {
    let (owner, name) = names(repository);
    let query = format!(
        "query($owner: String!, $name: String!, $number: Int!) {{ {LIMIT} \
         repository(owner: $owner, name: $name) {{ pullRequest(number: $number) {{ id ...brief }} }} }}{WHO}{BRIEF}"
    );
    json!({ "query": query, "variables": { "owner": owner, "name": name, "number": number } })
}

pub(crate) fn drafting(pull: &str, is_draft: bool) -> Value {
    let change = if is_draft { "convertPullRequestToDraft" } else { "markPullRequestReadyForReview" };
    let query = format!(
        "mutation($pull: ID!) {{ done: {change}(input: {{ pullRequestId: $pull }}) {{ \
         pullRequest {{ id ...brief }} }} }}{WHO}{BRIEF}"
    );
    json!({ "query": query, "variables": { "pull": pull } })
}

pub(crate) fn line_query(repository: &str, line: &str) -> Value {
    let (owner, name) = names(repository);
    let query = format!(
        "query($owner: String!, $name: String!, $line: String!) {{ {LIMIT} \
         repository(owner: $owner, name: $name) {{ id ref(qualifiedName: $line) {{ target {{ oid }} }} }} }}"
    );
    let line = format!("refs/heads/{line}");
    json!({ "query": query, "variables": { "owner": owner, "name": name, "line": line } })
}

/// GitHub compares and deletes in one step, so a commit that comes meanwhile isn't lost.
pub(crate) fn deleting(repository_id: &str, line: &str, commit: &str) -> Value {
    let query = "mutation($repository: ID!, $changes: [RefUpdate!]!) { \
                 updateRefs(input: { repositoryId: $repository, refUpdates: $changes }) { clientMutationId } }";
    let change = json!({ "name": format!("refs/heads/{line}"), "beforeOid": commit, "afterOid": NOTHING });
    json!({ "query": query, "variables": { "repository": repository_id, "changes": [change] } })
}

/// GitHub answers with success even if it did nothing.
pub(crate) fn drafted(found: Found<Drafted>) -> Result<Summary, HostError> {
    if let Some(error) = found.errors.first() {
        return Err(error.refusal());
    }
    let pull = found.data.and_then(|data| data.done).and_then(|done| done.pull_request);
    let missing = || HostError {
        kind: HostErrorKind::Unavailable,
        message: "GitHub didn't say whether it was changed.".into(),
    };
    Ok(pull.ok_or_else(missing)?.brief.summary())
}
