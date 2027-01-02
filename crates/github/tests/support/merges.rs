//! Merging, drafts and lines, as the documentation of GitHub describes them. An administrator is the one that matters:
//! the older address to merge at lets them skip every rule without a word.

use std::collections::{BTreeMap, BTreeSet};

use axum::http::{Method, StatusCode};
use jiff::Timestamp;
use serde_json::{Value, json};

use super::{pull::Pull, server::Known};

pub(crate) type Said = (StatusCode, String, u32);

/// The settings of a repository, and what the user may do there.
#[derive(Clone)]
#[expect(clippy::struct_excessive_bools, reason = "each one is a setting of its own")]
pub(crate) struct Settings {
    pub(crate) permission: &'static str,
    /// May go past the rules, if a request says so.
    pub(crate) is_admin: bool,
    pub(crate) methods: Vec<&'static str>,
    /// Checks that the protection of the branch needs.
    pub(crate) checks: Vec<&'static str>,
    /// Checks that a ruleset needs.
    pub(crate) rule_checks: Vec<&'static str>,
    pub(crate) needs_threads: bool,
    /// A ruleset needs signed commits, and these aren't.
    pub(crate) needs_signatures: bool,
    pub(crate) is_strict: bool,
    pub(crate) has_queue: bool,
    /// Rules that only this server knows about.
    pub(crate) has_secret_rule: bool,
    /// An older GitHub that a company runs itself.
    pub(crate) is_old: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            permission: "WRITE",
            is_admin: false,
            methods: vec!["MERGE", "SQUASH", "REBASE"],
            checks: Vec::new(),
            rule_checks: Vec::new(),
            needs_threads: false,
            needs_signatures: false,
            is_strict: false,
            has_queue: false,
            has_secret_rule: false,
            is_old: false,
        }
    }
}

/// A merge that runs in the background.
struct Job {
    repository: String,
    number: u64,
    order: Value,
    result: Option<Value>,
}

#[derive(Default)]
pub(crate) struct Merges {
    pub(crate) settings: BTreeMap<String, Settings>,
    jobs: Vec<Job>,
    queued: BTreeSet<(String, u64)>,
    gone: BTreeSet<(String, String)>,
    /// Pushed while the next merge is on its way.
    pub(crate) pushed: Option<String>,
    /// How often a merge says that it isn't done.
    pub(crate) rounds: usize,
    /// How each one was merged, such as `1 squash` or `1 squash past the rules`.
    pub(crate) done: Vec<String>,
    pub(crate) reviewers: Vec<Value>,
}

fn answer(status: StatusCode, body: &Value) -> Said {
    (status, body.to_string(), 1)
}

fn failed(message: &str) -> Value {
    json!({ "status": "failed", "details": { "message": message } })
}

fn unmet(settings: &Settings, pull: &Pull) -> bool {
    let has_passed = |name: &&&str| {
        pull.checks.iter().any(|check| check["name"] == **name && check["conclusion"] == "SUCCESS")
    };
    let checks = settings.checks.iter().chain(&settings.rule_checks);
    let is_open = |thread: &Value| thread["isResolved"] == false;
    checks.clone().any(|name| !has_passed(&name))
        || matches!(pull.decision, Some("REVIEW_REQUIRED" | "CHANGES_REQUESTED"))
        || settings.needs_threads && pull.threads.iter().any(is_open)
        || settings.needs_signatures
        || settings.has_secret_rule
}

impl Known {
    pub(crate) fn settings(&mut self, repository: &str) -> &mut Settings {
        self.merges.settings.entry(repository.into()).or_default()
    }

    fn pull(&mut self, repository: &str, number: u64) -> &mut Pull {
        let pulls = self.repositories.get_mut(repository).unwrap();
        pulls.iter_mut().find(|pull| pull.number == number).unwrap()
    }

    /// `merge-async`, `merge` and `requested_reviewers`.
    pub(crate) fn act(&mut self, method: &Method, path: &str, body: &[u8], now: Timestamp) -> Option<Said> {
        let parts: Vec<_> = path.split('/').collect();
        let ["repos", owner, name, "pulls", number, action, rest @ ..] = parts.as_slice() else {
            return None;
        };
        let (repository, number) = (format!("{owner}/{name}"), number.parse().unwrap());
        let body = || serde_json::from_slice::<Value>(body).unwrap();
        let missing = answer(StatusCode::NOT_FOUND, &json!({ "message": "Not Found" }));
        Some(match (method.as_str(), *action, rest) {
            ("POST", "requested_reviewers", []) => {
                let body = body();
                if body["reviewers"].as_array().unwrap().iter().any(|name| name == "stranger") {
                    let problem = "Reviews may only be requested from collaborators.";
                    return Some(answer(StatusCode::UNPROCESSABLE_ENTITY, &json!({ "message": problem })));
                }
                self.merges.reviewers.push(body["reviewers"].clone());
                answer(StatusCode::CREATED, &json!({}))
            }
            ("PUT" | "GET", "merge-async", _) if self.settings(&repository).is_old => missing,
            ("PUT", "merge-async", []) => self.ask_for_merge(&repository, number, body(), now),
            ("GET", "merge-async", [id]) => {
                match id.parse::<usize>().ok().filter(|id| *id < self.merges.jobs.len()) {
                    Some(id) => {
                        self.run(id, now);
                        answer(StatusCode::OK, &self.told(id))
                    }
                    None => missing,
                }
            }
            // Rules hold for administrators only if the repository says so, and this address asks nobody.
            ("PUT", "merge", []) => {
                let (settings, order) = (self.settings(&repository).clone(), body());
                if unmet(&settings, self.pull(&repository, number)) && !settings.is_admin {
                    let message = json!({ "message": "Repository rule violations found" });
                    return Some(answer(StatusCode::METHOD_NOT_ALLOWED, &message));
                }
                self.merge(&repository, number, &order, now);
                answer(StatusCode::OK, &json!({ "merged": true }))
            }
            _ => return None,
        })
    }

    fn ask_for_merge(&mut self, repository: &str, number: u64, order: Value, now: Timestamp) -> Said {
        assert!(order["merge_action"] != "merge_queue" || order["merge_method"].is_null(), "{order}");
        let is_queued = self.merges.queued.contains(&(repository.to_owned(), number));
        let pull = self.pull(repository, number);
        let refused = |message| answer(StatusCode::BAD_REQUEST, &failed(message));
        match pull.state {
            "MERGED" => {
                let details = json!({ "message": "Pull Request is already merged", "sha": "m" });
                return answer(StatusCode::OK, &json!({ "status": "merged", "details": details }));
            }
            "CLOSED" => return refused("Pull Request is closed"),
            _ if pull.is_draft => return refused("Pull Request is still a draft"),
            _ if is_queued => {
                let details = json!({ "message": "Pull Request is in the merge queue" });
                return answer(StatusCode::OK, &json!({ "status": "enqueued", "details": details }));
            }
            _ => {}
        }
        let is_same =
            |job: &Job| job.repository == repository && job.number == number && job.result.is_none();
        if let Some(id) = self.merges.jobs.iter().position(is_same) {
            return answer(StatusCode::CONFLICT, &self.told(id));
        }
        self.merges.jobs.push(Job { repository: repository.into(), number, order, result: None });
        if let Some(commit) = self.merges.pushed.take() {
            let pull = self.pull(repository, number);
            (pull.commit, pull.updated) = (commit, now);
        }
        answer(StatusCode::ACCEPTED, &self.told(self.merges.jobs.len() - 1))
    }

    fn told(&self, id: usize) -> Value {
        let Job { order, result, .. } = &self.merges.jobs[id];
        let details = json!({
            "message": "Merge request accepted", "uuid": id.to_string(), "merge_action": order["merge_action"],
            "merge_method": order["merge_method"].as_str().unwrap_or("default"),
            "expected_head_sha": order["sha"], "bypass_rules": order["bypass_rules"],
        });
        result.clone().unwrap_or_else(|| json!({ "status": "pending", "details": details }))
    }

    /// What happens in the background. Rules count only now.
    fn run(&mut self, id: usize, now: Timestamp) {
        if self.merges.rounds > 0 {
            self.merges.rounds -= 1;
            return;
        }
        let Job { repository, number, order, result } = &self.merges.jobs[id];
        if result.is_some() {
            return;
        }
        let (repository, number, order) = (repository.clone(), *number, order.clone());
        let settings = self.settings(&repository).clone();
        let pull = self.pull(&repository, number).clone();
        let may_pass = settings.is_admin && order["bypass_rules"] == true;
        let method = order["merge_method"].as_str().unwrap_or("merge").to_uppercase();
        self.merges.jobs[id].result = Some(if order["sha"] != *pull.commit {
            failed("Head branch was modified. Review and try the merge again.")
        } else if pull.merge_state == "DIRTY" {
            failed("Pull Request has merge conflicts")
        } else if !settings.methods.contains(&&*method) {
            failed("This way to merge isn't allowed on this repository.")
        } else if unmet(&settings, &pull) && !may_pass {
            failed("Repository rule violations found")
        } else if order["merge_action"] == "merge_queue" {
            assert!(settings.has_queue);
            self.merges.queued.insert((repository, number));
            json!({ "status": "enqueued", "details": { "message": "Added to the merge queue" } })
        } else if settings.has_queue && !may_pass {
            failed("Changes must be made through the merge queue")
        } else {
            self.merge(&repository, number, &order, now);
            json!({ "status": "merged", "details": { "message": "Merged", "sha": "m" } })
        });
    }

    fn merge(&mut self, repository: &str, number: u64, order: &Value, now: Timestamp) {
        let settings = self.settings(repository).clone();
        let pull = self.pull(repository, number);
        let how = if unmet(&settings, pull) || settings.has_queue { " past the rules" } else { "" };
        (pull.state, pull.updated) = ("MERGED", now);
        let method = order["merge_method"].as_str().unwrap_or("merge");
        self.merges.done.push(format!("{number} {method}{how}"));
    }

    fn line(&self, repository: &str, line: &str) -> Option<String> {
        let is_gone = self.merges.gone.contains(&(repository.into(), line.into()));
        let mut pulls =
            self.repositories.iter().flat_map(|(name, pulls)| pulls.iter().map(move |one| (name, one)));
        let pull = pulls.find(|(name, pull)| pull.line == line && pull.from.unwrap_or(name) == repository);
        pull.filter(|_| !is_gone).map(|(_, pull)| pull.commit.clone())
    }

    /// Everything that is asked in GitHub's query language, besides the details of several at once.
    pub(crate) fn asked(&mut self, body: &Value, now: Timestamp) -> Option<Said> {
        let (query, variables) = (body["query"].as_str().unwrap(), &body["variables"]);
        let text = |name: &str| variables[name].as_str().unwrap_or_default().to_owned();
        let name = format!("{}/{}", text("owner"), text("name"));
        let repository = |found: Value| json!({ "data": { "rateLimit": "RATE", "repository": found } });
        let found = if query.starts_with("mutation") && query.contains("updateRefs") {
            let change = &variables["changes"][0];
            let line = change["name"].as_str().unwrap().strip_prefix("refs/heads/").unwrap().to_owned();
            let place = text("repository");
            assert_eq!(change["afterOid"], "0".repeat(40));
            if change["beforeOid"] == json!(self.line(&place, &line)) {
                self.merges.gone.insert((place, line));
                json!({ "data": { "updateRefs": { "clientMutationId": null } } })
            } else {
                let error =
                    json!({ "type": "UNPROCESSABLE", "message": "Reference has changed", "path": [] });
                json!({ "data": { "updateRefs": null }, "errors": [error] })
            }
        } else if query.starts_with("mutation") {
            let pull = text("pull");
            let (place, number) = pull.split_once('#').unwrap();
            let pull = self.pull(place, number.parse().unwrap());
            if pull.state != "OPEN" {
                let error = json!({ "type": "UNPROCESSABLE", "message": "It is closed", "path": ["done"] });
                return Some(answer(StatusCode::OK, &json!({ "data": { "done": null }, "errors": [error] })));
            }
            (pull.is_draft, pull.updated) = (query.contains("convertPullRequestToDraft"), now);
            json!({ "data": { "done": { "pullRequest": pull.named(place) } } })
        } else if query.contains("viewerDefaultMergeMethod") {
            let number = variables["number"].as_u64().unwrap();
            let settings = self.settings(&name).clone();
            let is_queued = self.merges.queued.contains(&(name.clone(), number));
            let after = variables["after"].as_str();
            let mut found = repository(state(&settings, self.pull(&name, number), &name, is_queued, after));
            found["errors"] = std::mem::take(&mut self.errors).into();
            found
        } else if query.contains("node(id: $thread)") {
            let mut threads = self.repositories.values().flatten().flat_map(|pull| &pull.threads);
            let thread = threads.find(|thread| thread["id"] == variables["thread"]).unwrap();
            let all = thread["comments"]["nodes"].as_array().unwrap();
            let comments = super::pull::last(all, 100, variables["cursor"].as_str());
            json!({ "data": { "rateLimit": "RATE", "node": { "comments": comments } } })
        } else if query.contains("$cursor") {
            let pull = self.pull(&name, variables["number"].as_u64().unwrap());
            repository(json!({ "pullRequest": pull.more(query, variables["cursor"].as_str()) }))
        } else if query.contains("ref(qualifiedName") {
            let line = text("line").strip_prefix("refs/heads/").unwrap().to_owned();
            let target = self.line(&name, &line).map(|commit| json!({ "target": { "oid": commit } }));
            repository(json!({ "id": name, "ref": target }))
        } else if query.contains("id ...brief") {
            let pull = self.pull(&name, variables["number"].as_u64().unwrap());
            repository(json!({ "pullRequest": pull.named(&name) }))
        } else {
            return None;
        };
        Some(answer(StatusCode::OK, &found))
    }
}

fn state(settings: &Settings, pull: &Pull, repository: &str, is_queued: bool, after: Option<&str>) -> Value {
    let status = match pull.merge_state {
        "CLEAN" if pull.is_draft => "DRAFT",
        "CLEAN" if unmet(settings, pull) => "BLOCKED",
        other => other,
    };
    let required = settings.checks.iter().chain(&settings.rule_checks);
    let checks = pull.checks.iter().cloned().map(|mut check| {
        check["isRequired"] = required.clone().any(|name| check["name"] == **name).into();
        check
    });
    let checks: Vec<Value> = checks.collect();
    let checks = (!checks.is_empty())
        .then(|| json!({ "state": pull.checks_state, "contexts": super::pull::first(&checks, 100, after) }));
    let mut rules = vec![json!({ "type": "DELETION", "parameters": null })];
    if !settings.rule_checks.is_empty() {
        let contexts: Vec<_> = settings.rule_checks.iter().map(|name| json!({ "context": name })).collect();
        rules.push(json!({ "type": "REQUIRED_STATUS_CHECKS", "parameters": {
            "requiredStatusChecks": contexts, "strictRequiredStatusChecksPolicy": settings.is_strict,
        } }));
    }
    if settings.needs_signatures {
        rules.push(json!({ "type": "REQUIRED_SIGNATURES", "parameters": null }));
    }
    let allows = |method| settings.methods.contains(&method);
    let protection = json!({
        "requiredApprovingReviewCount": 2, "requiredStatusCheckContexts": settings.checks,
        "requiresConversationResolution": settings.needs_threads, "requiresLinearHistory": false,
        "requiresSignatures": false,
    });
    let mut detailed = pull.detailed(repository);
    let more = json!({
        "mergeStateStatus": status, "viewerCanMergeAsAdmin": settings.is_admin, "isInMergeQueue": is_queued,
        "isMergeQueueEnabled": settings.has_queue, "stackEntry": pull.stacked.map(|at| json!({ "position": at })),
        "mergeable": match status { "DIRTY" => "CONFLICTING", "UNKNOWN" => "UNKNOWN", _ => "MERGEABLE" },
        "commits": { "nodes": [{ "commit": { "oid": pull.commit, "statusCheckRollup": checks } }] },
        "baseRef": {
            "refUpdateRule": protection, "branchProtectionRule": null,
            "rules": { "totalCount": rules.len(), "nodes": rules },
        },
    });
    detailed = super::pull::with(detailed, &more);
    json!({
        "viewerPermission": settings.permission, "isArchived": false, "mergeCommitAllowed": allows("MERGE"),
        "squashMergeAllowed": allows("SQUASH"), "rebaseMergeAllowed": allows("REBASE"),
        "viewerDefaultMergeMethod": "SQUASH", "deleteBranchOnMerge": false, "pullRequest": detailed,
    })
}
