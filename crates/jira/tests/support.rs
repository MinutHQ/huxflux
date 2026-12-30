use huxflux_jira::Jira;
use huxflux_kernel::ApiKey;
use huxflux_tasks::Progress;
use huxflux_trackerkit::{
    Answered, Asked,
    suite::{Board, KEY, ME, Place},
};
use huxflux_trackers::{Access, Issue, IssueComment, IssueState};
use serde_json::{Value, json};

/// `me@example.com:secret-key`
const BASIC: &str = "Basic bWVAZXhhbXBsZS5jb206c2VjcmV0LWtleQ==";

pub(crate) async fn place() -> Place {
    Place::new(answer, |service, wire| {
        let access = Access {
            // Some have theirs below a path.
            address: Some(service.address.join("tracker/").unwrap()),
            account: Some("me@example.com".into()),
            key: ApiKey::try_from(KEY.to_owned()).unwrap(),
            person: Some(ME.into()),
        };
        (Box::new(Jira::with_wire(wire)), access)
    })
    .await
}

fn answer(board: &mut Board, asked: &Asked) -> Answered {
    assert_eq!(asked.authorization, BASIC);
    let path = asked.path.strip_prefix("/tracker/rest/api/3/").unwrap();
    let path: Vec<_> = path.split('/').collect();
    let answered = match (asked.method.as_str(), path.as_slice()) {
        ("GET", ["myself"]) => json!({ "accountId": ME, "displayName": "Me" }),
        ("POST", ["issue", "bulkfetch"]) => {
            let is_wanted = |issue: &&Issue| {
                asked.body["issueIdsOrKeys"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|id| *id == issue.id || *id == issue.key)
            };
            let found: Vec<_> = board.issues.iter().filter(is_wanted).map(read).collect();
            json!({ "issues": found, "issueErrors": [] })
        }
        ("POST", ["search", "jql"]) => search(board, &asked.body),
        ("GET", ["issue", id, "comment"]) => {
            assert_eq!(asked.query["orderBy"], "-created");
            let comments =
                board.comments.iter().rev().filter(|(on, _)| on == id).map(|(_, comment)| said(comment));
            json!({ "comments": comments.collect::<Vec<_>>(), "total": 1 })
        }
        ("POST", ["issue", id, "comment"]) => {
            let comment = IssueComment {
                id: format!("comment-{}", board.comments.len()),
                author: "Me".into(),
                is_own: true,
                text: asked.body["body"].to_string(),
                at_ms: 0,
            };
            board.comments.push(((*id).into(), comment.clone()));
            json!({ "id": comment.id })
        }
        ("GET", ["issue", _, "transitions"]) => {
            // The first one is the way that the board shows first.
            let options =
                board.states.iter().map(|(state, id)| json!({ "id": id, "name": "Go", "to": shown(state) }));
            json!({ "transitions": options.collect::<Vec<_>>() })
        }
        ("POST", ["issue", id, "transitions"]) => {
            let to = asked.body["transition"]["id"].as_str().unwrap();
            return match board.move_to(id, to) {
                Some(_) => (204, Vec::new(), Value::Null),
                None => (400, Vec::new(), json!({ "errorMessages": ["No such transition."] })),
            };
        }
        other => panic!("unexpected {other:?}"),
    };
    (200, Vec::new(), answered)
}

fn search(board: &Board, body: &Value) -> Value {
    let jql = body["jql"].as_str().unwrap();
    assert!(jql.starts_with("statusCategory != Done AND (("), "{jql}");
    let has = |part: &str| jql.contains(part);
    let fits = |issue: &&Issue| {
        issue.state.progress != Progress::Done
            && (!has("project = \"Website\"") || issue.projects.iter().any(|name| name == "Website"))
            && (!has("labels = \"agent\"") || issue.labels.iter().any(|label| label == "agent"))
            && (!has("assignee = currentUser()") || issue.is_mine)
    };
    let found = board.issues.iter().filter(fits).cloned().collect();
    let (found, next) = board.paged(found, body["nextPageToken"].as_str());
    let issues: Vec<_> = found.iter().map(read).collect();
    let mut answer = json!({ "issues": issues, "isLast": next.is_none() });
    if let Some(next) = next {
        answer["nextPageToken"] = next.into();
    }
    answer
}

fn shown(state: &IssueState) -> Value {
    let category = match state.progress {
        Progress::Open => "new",
        Progress::Started => "indeterminate",
        Progress::Done | Progress::Closed => "done",
    };
    json!({ "id": "1", "name": state.name, "statusCategory": { "key": category } })
}

fn document(text: &str) -> Value {
    let paragraph =
        |text: &str| json!({ "type": "paragraph", "content": [{ "type": "text", "text": text }] });
    json!({ "type": "doc", "version": 1, "content": text.split("\n\n").map(paragraph).collect::<Vec<_>>() })
}

fn read(issue: &Issue) -> Value {
    json!({ "id": issue.id, "key": issue.key, "fields": {
        "summary": issue.title,
        "description": document(&issue.text),
        "status": shown(&issue.state),
        "priority": { "name": issue.priority },
        "labels": issue.labels,
        "updated": issue.version,
        "project": { "key": "WEB", "name": "Website" },
        "assignee": issue.is_mine.then(|| json!({ "accountId": ME, "displayName": "Me" })),
    } })
}

fn said(comment: &IssueComment) -> Value {
    let id = if comment.is_own { ME } else { "user-other" };
    let body =
        if comment.is_own { serde_json::from_str(&comment.text).unwrap() } else { document(&comment.text) };
    json!({
        "id": comment.id,
        "author": { "accountId": id, "displayName": comment.author },
        "body": body,
        "created": "2026-01-01T00:00:00.000+0000",
    })
}
