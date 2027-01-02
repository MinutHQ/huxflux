//! What GitHub is asked right before a merge, and the form of the answer.

use huxflux_pulls::MergeMethod;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::github_query::{BRIEF, Brief, CommitNode, Limit, List, Problem, Queried, WHO};

/// `isRequired` counts both kinds of protection. Only administrators may see `branchProtectionRule`.
const FIELDS: &str = "
  viewerPermission isArchived mergeCommitAllowed squashMergeAllowed rebaseMergeAllowed
  viewerDefaultMergeMethod deleteBranchOnMerge
  pullRequest(number: $number) {
    ...brief mergeable mergeStateStatus reviewDecision viewerCanMergeAsAdmin isInMergeQueue isMergeQueueEnabled
    stackEntry { position }
    commits(last: 1) { nodes { commit { oid statusCheckRollup { state contexts(first: 100, after: $after) {
      totalCount pageInfo { hasNextPage endCursor } nodes {
        __typename
        ... on CheckRun { name status conclusion detailsUrl isRequired(pullRequestNumber: $number)
          checkSuite { workflowRun { workflow { name } } } }
        ... on StatusContext { context state targetUrl isRequired(pullRequestNumber: $number) }
      }
    } } } } }
    reviewThreads(last: 100) { totalCount nodes { isResolved } }
    baseRef {
      refUpdateRule { requiredApprovingReviewCount requiredStatusCheckContexts requiresConversationResolution
        requiresLinearHistory requiresSignatures }
      branchProtectionRule { requiresStrictStatusChecks requiresDeployments lockBranch }
      rules(first: 100) { totalCount nodes { type parameters {
        ... on PullRequestParameters { allowedMergeMethods requiredApprovingReviewCount
          requiredReviewThreadResolution }
        ... on RequiredStatusChecksParameters { requiredStatusChecks { context }
          strictRequiredStatusChecksPolicy }
      } } }
    }
  }";

pub(crate) fn state_query(repository: &str, number: u64, after: Option<&str>) -> Value {
    let (owner, name) = repository.split_once('/').unwrap_or_default();
    let query = format!(
        "query($owner: String!, $name: String!, $number: Int!, $after: String) {{ \
         rateLimit {{ cost limit remaining resetAt }} repository(owner: $owner, name: $name) {{{FIELDS}}} }}{WHO}{BRIEF}"
    );
    let variables = json!({ "owner": owner, "name": name, "number": number, "after": after });
    json!({ "query": query, "variables": variables })
}

#[derive(Deserialize)]
pub(crate) struct Stated {
    pub(crate) data: Option<StateData>,
    #[serde(default)]
    pub(crate) errors: Vec<Problem>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StateData {
    pub(crate) rate_limit: Option<Limit>,
    pub(crate) repository: Option<Base>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(clippy::struct_excessive_bools, reason = "GitHub answers with these")]
pub(crate) struct Base {
    pub(crate) viewer_permission: Option<String>,
    pub(crate) is_archived: bool,
    merge_commit_allowed: bool,
    squash_merge_allowed: bool,
    rebase_merge_allowed: bool,
    viewer_default_merge_method: Option<String>,
    pub(crate) delete_branch_on_merge: bool,
    pub(crate) pull_request: Option<Merged>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Merged {
    #[serde(flatten)]
    pub(crate) brief: Brief,
    pub(crate) mergeable: String,
    pub(crate) merge_state_status: String,
    pub(crate) review_decision: Option<String>,
    pub(crate) viewer_can_merge_as_admin: bool,
    pub(crate) is_in_merge_queue: bool,
    pub(crate) is_merge_queue_enabled: bool,
    pub(crate) stack_entry: Option<StackEntry>,
    pub(crate) commits: List<CommitNode>,
    pub(crate) review_threads: List<ThreadState>,
    pub(crate) base_ref: Option<BaseRef>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ThreadState {
    pub(crate) is_resolved: bool,
}

#[derive(Deserialize)]
pub(crate) struct StackEntry {
    pub(crate) position: u32,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BaseRef {
    pub(crate) ref_update_rule: Option<Protection>,
    pub(crate) branch_protection_rule: Option<Hidden>,
    pub(crate) rules: Option<List<Rule>>,
}

impl Queried for Stated {
    fn limit(&self) -> Option<&Limit> {
        self.data.as_ref()?.rate_limit.as_ref()
    }

    fn errors(&self) -> &[Problem] {
        &self.errors
    }
}

/// What everyone may see of a protected branch.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Protection {
    pub(crate) required_approving_review_count: Option<u32>,
    pub(crate) required_status_check_contexts: Option<Vec<Option<String>>>,
    pub(crate) requires_conversation_resolution: bool,
    pub(crate) requires_linear_history: bool,
    pub(crate) requires_signatures: bool,
}

/// What only administrators may see of it.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Hidden {
    pub(crate) requires_strict_status_checks: bool,
    pub(crate) requires_deployments: bool,
    pub(crate) lock_branch: bool,
}

#[derive(Deserialize)]
pub(crate) struct Rule {
    #[serde(rename = "type")]
    pub(crate) kind: String,
    pub(crate) parameters: Option<Parameters>,
}

/// Of the kinds of rules that are asked about in full.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Parameters {
    pub(crate) allowed_merge_methods: Option<Vec<String>>,
    pub(crate) required_approving_review_count: Option<u32>,
    pub(crate) required_review_thread_resolution: bool,
    pub(crate) required_status_checks: Vec<RequiredCheck>,
    pub(crate) strict_required_status_checks_policy: bool,
}

#[derive(Deserialize)]
pub(crate) struct RequiredCheck {
    pub(crate) context: String,
}

fn method(word: &str) -> Option<MergeMethod> {
    match word {
        "MERGE" => Some(MergeMethod::Merge),
        "SQUASH" => Some(MergeMethod::Squash),
        "REBASE" => Some(MergeMethod::Rebase),
        _ => None,
    }
}

impl Base {
    /// What both the settings of the repository and all rules of the line allow.
    pub(crate) fn methods(&self, base: &BaseRef) -> Vec<MergeMethod> {
        let is_linear = base.ref_update_rule.as_ref().is_some_and(|rule| rule.requires_linear_history)
            || base.rules().any(|rule| rule.kind == "REQUIRED_LINEAR_HISTORY");
        let all = [
            (self.merge_commit_allowed && !is_linear, "MERGE"),
            (self.squash_merge_allowed, "SQUASH"),
            (self.rebase_merge_allowed, "REBASE"),
        ];
        let is_ruled_out = |word: &str| {
            let mut allowed = base.parameters().filter_map(|one| one.allowed_merge_methods.as_ref());
            allowed.any(|allowed| !allowed.iter().any(|one| one == word))
        };
        let all = all.into_iter().filter(|(is_allowed, word)| *is_allowed && !is_ruled_out(word));
        all.filter_map(|(_, word)| method(word)).collect()
    }

    pub(crate) fn usual(&self) -> Option<MergeMethod> {
        method(self.viewer_default_merge_method.as_deref()?)
    }
}

impl BaseRef {
    pub(crate) fn rules(&self) -> impl Iterator<Item = &Rule> {
        self.rules.iter().flat_map(|rules| rules.nodes.iter().flatten())
    }

    pub(crate) fn parameters(&self) -> impl Iterator<Item = &Parameters> {
        self.rules().filter_map(|rule| rule.parameters.as_ref())
    }
}
