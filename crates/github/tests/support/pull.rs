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

    pub(crate) fn detailed(&self, repository: &str) -> Value {
        let nodes = |all: &Vec<Value>| json!({ "totalCount": all.len(), "nodes": all });
        let checks = (!self.checks.is_empty())
            .then(|| json!({ "state": self.checks_state, "contexts": nodes(&self.checks) }));
        json!({
            "number": self.number, "url": self.url(repository), "title": format!("Title {}", self.number),
            "state": self.state, "isDraft": self.is_draft, "headRefName": self.line, "headRefOid": self.commit,
            "baseRefName": "main", "createdAt": self.created, "updatedAt": self.updated, "closedAt": self.closed(),
            "mergeable": "MERGEABLE", "mergeStateStatus": self.merge_state, "reviewDecision": self.decision,
            "author": { "__typename": "User", "login": "Me" },
            "headRepository": { "nameWithOwner": self.from.unwrap_or(repository) },
            "commits": { "nodes": [{ "commit": { "oid": self.commit, "statusCheckRollup": checks } }] },
            "reviews": nodes(&self.reviews), "reviewThreads": nodes(&self.threads),
            "comments": nodes(&self.comments),
        })
    }
}
