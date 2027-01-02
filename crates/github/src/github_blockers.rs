//! Everything that stands in the way of a merge. GitHub rarely says what does. An administrator is told that a merge
//! is possible, so what isn't found here would be skipped without a word.

use std::collections::BTreeSet;

use huxflux_pulls::{Blocker, CheckState, MergeState, Reason};

use crate::{
    github_query::{Context, List},
    github_state::{Base, BaseRef, Merged},
};

/// Rules that are looked at one by one, or that have nothing to do with a merge.
const UNDERSTOOD: [&str; 9] = [
    "CREATION",
    "DELETION",
    "MERGE_QUEUE",
    "NON_FAST_FORWARD",
    "PULL_REQUEST",
    "REQUIRED_LINEAR_HISTORY",
    "REQUIRED_REVIEW_THREAD_RESOLUTION",
    "REQUIRED_SIGNATURES",
    "REQUIRED_STATUS_CHECKS",
];

fn blocker(reason: Reason, can_skip: bool) -> Blocker {
    Blocker { reason, name: None, note: None, can_skip }
}

fn other(name: &str, note: String, can_skip: bool) -> Blocker {
    Blocker { reason: Reason::Other, name: Some(name.into()), note: Some(note), can_skip }
}

/// `contexts` are the checks from all pages.
pub(crate) fn merge_state(base: &Base, pull: &Merged, contexts: Vec<Context>) -> MergeState {
    let Merged { brief, base_ref, .. } = pull;
    let nothing = BaseRef::default();
    let line = base_ref.as_ref().unwrap_or(&nothing);
    let mut blockers = basic(base, pull);
    let (status, may_skip) = (pull.merge_state_status.as_str(), pull.viewer_can_merge_as_admin);
    // For everyone else GitHub's own word is enough, and it knows better which run of a check counts.
    if may_skip || matches!(status, "BEHIND" | "BLOCKED") {
        blockers.extend(checks(pull, line, contexts));
        blockers.extend(reviews(pull, line));
    }
    if status == "BLOCKED" && (may_skip || blockers.is_empty()) {
        blockers.extend(unknown_rules(line));
        if is_strict(line) {
            let note = Some("GitHub doesn't say whether it has them.".into());
            blockers.push(Blocker { note, ..blocker(Reason::Behind, true) });
        }
    }
    if status == "BEHIND" {
        blockers.push(blocker(Reason::Behind, true));
    }
    if pull.is_merge_queue_enabled {
        blockers.push(blocker(Reason::MergeQueue, true));
    } else if status == "BLOCKED" && blockers.is_empty() {
        // Nobody can agree to skip what can't be named.
        blockers.push(blocker(Reason::Other, false));
    }
    let methods = base.methods(line);
    MergeState {
        methods,
        usual: base.usual(),
        blockers,
        may_skip,
        is_queued: pull.is_in_merge_queue,
        deletes_line: base.delete_branch_on_merge,
        summary: brief.summary(),
    }
}

/// What nobody can go past.
fn basic(base: &Base, pull: &Merged) -> Vec<Blocker> {
    let status = pull.merge_state_status.as_str();
    let mut found = Vec::new();
    if pull.mergeable == "CONFLICTING" || status == "DIRTY" {
        found.push(blocker(Reason::Conflicts, false));
    } else if pull.mergeable != "MERGEABLE"
        || !matches!(status, "BEHIND" | "BLOCKED" | "CLEAN" | "DRAFT" | "HAS_HOOKS" | "UNSTABLE")
    {
        let note = "GitHub hasn't worked out yet whether it can be merged. Try again in a moment.";
        found.push(other("not_ready", note.into(), false));
    }
    if pull.brief.is_draft {
        found.push(blocker(Reason::Draft, false));
    }
    if !matches!(base.viewer_permission.as_deref(), Some("ADMIN" | "MAINTAIN" | "WRITE")) {
        found.push(blocker(Reason::NotAllowed, false));
    }
    if base.is_archived {
        found.push(other("archived", "The repository is archived.".into(), false));
    }
    if pull.stack_entry.as_ref().is_some_and(|entry| entry.position > 1) {
        let note = "It is part of a stack, and GitHub would merge those below it too. Merge those first.";
        found.push(other("stack", note.into(), false));
    }
    found
}

fn checks(pull: &Merged, line: &BaseRef, contexts: Vec<Context>) -> Vec<Blocker> {
    let of_line = line.ref_update_rule.iter().filter_map(|rule| rule.required_status_check_contexts.as_ref());
    let of_rules = line.parameters().flat_map(|one| &one.required_status_checks).map(|one| &one.context);
    let mut missing: BTreeSet<String> =
        of_line.flat_map(|names| names.iter().flatten()).chain(of_rules).cloned().collect();
    let mut found = Vec::new();
    for context in contexts {
        let is_expected = missing.remove(context.name());
        if !is_expected && !context.is_required() {
            continue;
        }
        let check = context.check(&pull.brief.head_ref_oid);
        let reason = match check.state {
            CheckState::Passed | CheckState::Skipped => continue,
            CheckState::Failed | CheckState::Cancelled => Reason::ChecksFailing,
            CheckState::Pending | CheckState::Unknown => Reason::ChecksPending,
        };
        found.push(Blocker { name: Some(check.name), ..blocker(reason, true) });
    }
    let missing = missing.into_iter();
    found.extend(missing.map(|name| Blocker { name: Some(name), ..blocker(Reason::ChecksPending, true) }));
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found.dedup();
    found
}

fn reviews(pull: &Merged, line: &BaseRef) -> Vec<Blocker> {
    let mut found = Vec::new();
    let of_line = line.ref_update_rule.as_ref();
    match pull.review_decision.as_deref() {
        Some("CHANGES_REQUESTED") => found.push(blocker(Reason::ChangesRequested, true)),
        Some("REVIEW_REQUIRED") => {
            let of_rules = line.parameters().filter_map(|one| one.required_approving_review_count);
            let count = of_line.and_then(|rule| rule.required_approving_review_count);
            let most = count.into_iter().chain(of_rules).max().filter(|count| *count > 1);
            let note = most.map(|count| format!("It needs {count}."));
            found.push(Blocker { note, ..blocker(Reason::ReviewNeeded, true) });
        }
        _ => {}
    }
    let must_resolve = of_line.is_some_and(|rule| rule.requires_conversation_resolution)
        || line.parameters().any(|one| one.required_review_thread_resolution);
    let List { total, nodes, .. } = &pull.review_threads;
    let is_unknown = pull.merge_state_status == "BLOCKED" && *total > nodes.len();
    let is_open = nodes.iter().flatten().any(|thread| !thread.is_resolved) || is_unknown;
    if must_resolve && is_open {
        found.push(blocker(Reason::ThreadsOpen, true));
    }
    found
}

fn is_strict(line: &BaseRef) -> bool {
    line.branch_protection_rule.as_ref().is_some_and(|rule| rule.requires_strict_status_checks)
        || line.parameters().any(|one| one.strict_required_status_checks_policy)
}

/// GitHub doesn't say which of these are met. They are all named, so that none is skipped without a word.
fn unknown_rules(line: &BaseRef) -> Vec<Blocker> {
    let of_line = line.ref_update_rule.as_ref();
    let hidden = line.branch_protection_rule.as_ref();
    let own = [
        (of_line.is_some_and(|rule| rule.requires_signatures), "REQUIRED_SIGNATURES"),
        (hidden.is_some_and(|rule| rule.requires_deployments), "REQUIRED_DEPLOYMENTS"),
        (hidden.is_some_and(|rule| rule.lock_branch), "LOCK_BRANCH"),
    ];
    let own = own.into_iter().filter(|(is_there, _)| *is_there).map(|(_, name)| name);
    let rules = line.rules().map(|rule| rule.kind.as_str());
    let rules = rules.filter(|kind| *kind == "REQUIRED_SIGNATURES" || !UNDERSTOOD.contains(kind));
    let all: BTreeSet<&str> = own.chain(rules).collect();
    let mut found: Vec<_> = all.into_iter().map(rule).collect();
    if line.rules.as_ref().is_some_and(|rules| rules.total > rules.nodes.len()) {
        found.push(other("more_rules", "The repository has more rules than can be read.".into(), false));
    }
    found
}

fn rule(kind: &str) -> Blocker {
    let what = match kind {
        "CODE_SCANNING" => "scans of the code for problems",
        "COPILOT_CODE_REVIEW" => "a review by Copilot",
        "LOCK_BRANCH" => "a locked line that nobody may change",
        "REQUIRED_DEPLOYMENTS" => "a deployment before the merge",
        "REQUIRED_SIGNATURES" => "signed commits",
        "UPDATE" => "who may change this line",
        "WORKFLOWS" => "workflows that have to pass",
        _ => "",
    };
    let name = kind.to_lowercase();
    let what = if what.is_empty() { name.replace('_', " ") } else { what.into() };
    let note = format!("There is a rule about {what}, and GitHub doesn't say whether it is met.");
    other(&name, note, true)
}
