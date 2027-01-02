use jiff::Timestamp;
use serde_json::{Value, json};

/// A pull request as GitHub knows it.
#[derive(Clone, Default)]
pub(crate) struct Pull {
    pub(crate) number: u64,
    pub(crate) line: String,
    pub(crate) commit: String,
    /// Empty for the repository itself.
    pub(crate) from: Option<&'static str>,
    pub(crate) state: &'static str,
    pub(crate) is_draft: bool,
    pub(crate) created: Timestamp,
    pub(crate) updated: Timestamp,
    pub(crate) merge_state: &'static str,
    pub(crate) decision: Option<&'static str>,
    pub(crate) checks_state: &'static str,
    pub(crate) checks: Vec<Value>,
    pub(crate) reviews: Vec<Value>,
    pub(crate) threads: Vec<Value>,
    pub(crate) comments: Vec<Value>,
    pub(crate) requested: Vec<Value>,
    /// Its place in a stack of pull requests.
    pub(crate) stacked: Option<u32>,
}

/// The newest ones before a place, as GitHub gives them.
pub(crate) fn last(all: &[Value], most: usize, before: Option<&str>) -> Value {
    let end = before.map_or(all.len(), |before| before.parse().unwrap());
    let start = end.saturating_sub(most);
    let page = json!({ "hasPreviousPage": start > 0, "startCursor": start.to_string() });
    json!({ "totalCount": all.len(), "nodes": all[start..end], "pageInfo": page })
}

pub(crate) fn first(all: &[Value], most: usize, after: Option<&str>) -> Value {
    let start = after.map_or(0, |after| after.parse().unwrap());
    let end = all.len().min(start + most);
    let page = json!({ "hasNextPage": end < all.len(), "endCursor": end.to_string() });
    json!({ "totalCount": all.len(), "nodes": all[start..end], "pageInfo": page })
}

fn threads(all: &[Value], most: usize, comments: usize, before: Option<&str>) -> Value {
    let mut found = last(all, most, before);
    for thread in found["nodes"].as_array_mut().unwrap() {
        thread["comments"] = last(thread["comments"]["nodes"].as_array().unwrap(), comments, None);
    }
    found
}

pub(crate) fn open(number: u64, line: &str, commit: &str) -> Pull {
    Pull {
        number,
        line: line.into(),
        commit: commit.into(),
        state: "OPEN",
        merge_state: "CLEAN",
        checks_state: "SUCCESS",
        ..Pull::default()
    }
}

/// `result` is empty while it runs.
pub(crate) fn check(name: &str, result: &str) -> Value {
    let (status, conclusion) =
        if result.is_empty() { ("IN_PROGRESS", None) } else { ("COMPLETED", Some(result)) };
    json!({
        "__typename": "CheckRun", "name": name, "status": status, "conclusion": conclusion,
        "detailsUrl": format!("https://github.com/run/{name}"),
        "checkSuite": { "workflowRun": { "workflow": { "name": "CI" } } },
    })
}

pub(crate) fn said(id: &str, by: &str, association: &str, at: Timestamp) -> Value {
    json!({
        "id": id, "body": format!("about {id}"), "createdAt": at, "url": format!("https://github.com/{id}"),
        "authorAssociation": association, "viewerDidAuthor": by == "me", "isMinimized": false,
        "author": { "__typename": if by == "app" { "Bot" } else { "User" }, "login": by },
    })
}

pub(crate) fn requested(name: &str) -> Value {
    let who = json!({ "__typename": "User", "login": name, "isViewer": name == "me" });
    json!({ "requestedReviewer": who })
}

pub(crate) fn with(mut value: Value, more: &Value) -> Value {
    for (name, one) in more.as_object().unwrap() {
        value[name] = one.clone();
    }
    value
}

impl Pull {
    fn url(&self, repository: &str) -> String {
        format!("https://github.com/{repository}/pull/{}", self.number)
    }

    fn closed(&self) -> Option<Timestamp> {
        (self.state != "OPEN").then_some(self.updated)
    }

    pub(crate) fn listed(&self, repository: &str) -> Value {
        json!({
            "number": self.number, "html_url": self.url(repository), "title": format!("Title {}", self.number),
            "state": if self.state == "OPEN" { "open" } else { "closed" }, "draft": self.is_draft,
            "user": { "login": "Me" },
            "head": { "ref": self.line, "sha": self.commit, "repo": { "full_name": self.from.unwrap_or(repository) } },
            "base": { "ref": "main", "sha": "0" },
            "created_at": self.created, "updated_at": self.updated,
            "closed_at": self.closed(), "merged_at": self.closed().filter(|_| self.state == "MERGED"),
        })
    }

    /// With its ID, as needed to change it.
    pub(crate) fn named(&self, repository: &str) -> Value {
        with(self.detailed(repository), &json!({ "id": format!("{repository}#{}", self.number) }))
    }

    /// The page of one list that a query is about.
    pub(crate) fn more(&self, query: &str, cursor: Option<&str>) -> Value {
        if query.contains("contexts(first: 100") {
            let checks = json!({ "state": self.checks_state, "contexts": first(&self.checks, 100, cursor) });
            return json!({ "commits": { "nodes": [
                { "commit": { "oid": self.commit, "statusCheckRollup": checks } },
            ] } });
        }
        if query.contains("reviews(last: 100") {
            return json!({ "reviews": last(&self.reviews, 100, cursor) });
        }
        if query.contains("reviewThreads(last: 50") {
            return json!({ "reviewThreads": threads(&self.threads, 50, 50, cursor) });
        }
        json!({ "comments": last(&self.comments, 100, cursor) })
    }

    pub(crate) fn detailed(&self, repository: &str) -> Value {
        let checks = (!self.checks.is_empty())
            .then(|| json!({ "state": self.checks_state, "contexts": first(&self.checks, 100, None) }));
        json!({
            "number": self.number, "url": self.url(repository), "title": format!("Title {}", self.number),
            "state": self.state, "isDraft": self.is_draft, "headRefName": self.line, "headRefOid": self.commit,
            "baseRefName": "main", "createdAt": self.created, "updatedAt": self.updated, "closedAt": self.closed(),
            "additions": 10 + self.number, "deletions": self.number,
            "mergeable": "MERGEABLE", "mergeStateStatus": self.merge_state, "reviewDecision": self.decision,
            "author": { "__typename": "User", "login": "Me" },
            "headRepository": { "nameWithOwner": self.from.unwrap_or(repository) },
            "commits": { "nodes": [{ "commit": { "oid": self.commit, "statusCheckRollup": checks } }] },
            "reviews": last(&self.reviews, 50, None), "reviewThreads": threads(&self.threads, 30, 20, None),
            "comments": last(&self.comments, 50, None), "isInMergeQueue": false,
            "reviewRequests": first(&self.requested, 50, None),
        })
    }
}
