//! What is asked, in `GraphQL`.

use huxflux_trackers::Filter;
use serde_json::{Value, json};

pub(crate) const VIEWER: &str = "query { viewer { id displayName } }";

/// The newest comment is asked for too, so that a new one always counts as a change.
const ISSUE: &str = "fragment Read on Issue {
  id identifier url title description updatedAt priority priorityLabel
  state { name type }
  team { key name }
  project { name }
  assignee { id }
  labels(first: 50) { nodes { name } }
  comments(first: 1, orderBy: createdAt) { nodes { id } }
}";

const MOVED: &str = "mutation($id: String!, $state: String!) {
  issueUpdate(id: $id, input: { stateId: $state }) { success issue { state { name type } } }
}";

pub(crate) fn issues(ids: &[String]) -> (String, Value) {
    let query = "query($filter: IssueFilter, $first: Int) {
  issues(filter: $filter, first: $first, includeArchived: true) { nodes { ...Read trashed } }
}";
    (format!("{query}\n{ISSUE}"), json!({ "filter": { "id": { "in": ids } }, "first": ids.len() }))
}

pub(crate) fn matching(
    filters: &[Filter],
    changed_within_ms: Option<i64>,
    page: Option<&str>,
) -> (String, Value) {
    let query = "query($filter: IssueFilter, $after: String) {
  issues(filter: $filter, first: 50, after: $after, orderBy: createdAt) {
    nodes { ...Read }
    pageInfo { hasNextPage endCursor }
  }
}";
    let mut all = vec![
        json!({ "state": { "type": { "in": ["triage", "backlog", "unstarted", "started"] } } }),
        json!({ "or": filters.iter().map(filter).collect::<Vec<_>>() }),
    ];
    if let Some(within) = changed_within_ms {
        let minutes = within.div_euclid(60_000) + 1;
        all.push(json!({ "updatedAt": { "gte": format!("-PT{minutes}M") } }));
    }
    (format!("{query}\n{ISSUE}"), json!({ "filter": { "and": all }, "after": page }))
}

fn filter(filter: &Filter) -> Value {
    let mut all = Vec::new();
    if let Some(name) = &filter.project {
        let same = json!({ "eqIgnoreCase": name });
        all.push(json!({ "or": [
            { "project": { "name": same } }, { "team": { "name": same } }, { "team": { "key": same } },
        ] }));
    }
    if let Some(name) = &filter.label {
        all.push(json!({ "labels": { "some": { "name": { "eqIgnoreCase": name } } } }));
    }
    if filter.assigned_to_me {
        all.push(json!({ "assignee": { "isMe": { "eq": true } } }));
    }
    json!({ "and": all })
}

pub(crate) fn comments(issue: &str) -> (String, Value) {
    let query = "query($id: String!) {
  issue(id: $id) {
    comments(first: 50, orderBy: createdAt) {
      nodes { id body createdAt user { id displayName } botActor { name } externalUser { displayName } }
    }
  }
}";
    (query.into(), json!({ "id": issue }))
}

pub(crate) fn states(issue: &str) -> (String, Value) {
    let query = "query($id: String!) {
  issue(id: $id) { team { states(first: 100) { nodes { id name type position } } } }
}";
    (query.into(), json!({ "id": issue }))
}

pub(crate) fn move_issue(issue: &str, state: &str) -> (String, Value) {
    (MOVED.into(), json!({ "id": issue, "state": state }))
}

pub(crate) fn comment(issue: &str, id: &str, text: &str) -> (String, Value) {
    let query = "mutation($input: CommentCreateInput!) {
  commentCreate(input: $input) { success comment { id } }
}";
    (query.into(), json!({ "input": { "id": id, "issueId": issue, "body": text } }))
}
