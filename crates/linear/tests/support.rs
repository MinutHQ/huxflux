use huxflux_kernel::ApiKey;
use huxflux_linear::Linear;
use huxflux_trackerkit::{
    Answered, Asked, Fault,
    suite::{Board, KEY, ME, Place},
};
use huxflux_trackers::{Access, Issue, IssueComment, IssueState};
use serde_json::{Value, json};

const RESETS_AT_MS: i64 = 1_767_229_200_000;

pub(crate) async fn place() -> Place {
    Place::new(answer, |service, wire| {
        let key = ApiKey::try_from(KEY.to_owned()).unwrap();
        let access = Access { address: None, account: None, key, person: Some(ME.into()) };
        (Box::new(Linear::at(service.address.join("graphql").unwrap(), wire)), access)
    })
    .await
}

pub(crate) fn say(place: &Place, status: u16, remaining: u32, body: Value) {
    place.service.fail(Fault::Answer((status, limits(remaining), body)));
}

fn limits(remaining: u32) -> Vec<(&'static str, String)> {
    vec![
        ("x-ratelimit-requests-limit", "2500".into()),
        ("x-ratelimit-requests-remaining", remaining.to_string()),
        ("x-ratelimit-requests-reset", RESETS_AT_MS.to_string()),
    ]
}

fn answer(board: &mut Board, asked: &Asked) -> Answered {
    assert_eq!((asked.method.as_str(), asked.path.as_str()), ("POST", "/graphql"));
    // A key of a person comes without a word in front of it.
    assert_eq!(asked.authorization, KEY);
    let query = asked.body["query"].as_str().unwrap();
    let variables = &asked.body["variables"];
    let answered = if query.contains("viewer") {
        Some(json!({ "viewer": { "id": ME, "displayName": "Me" } }))
    } else if query.contains("issues(") {
        Some(issues(board, variables))
    } else if query.contains("issueUpdate(") {
        let id = variables["id"].as_str().unwrap();
        let state = board.move_to(id, variables["state"].as_str().unwrap());
        state.map(|state| json!({ "issueUpdate": { "success": true, "issue": { "state": shown(&state) } } }))
    } else if query.contains("commentCreate(") {
        comment(board, &variables["input"])
    } else if query.contains("states(") {
        let states = board.states.iter().rev().enumerate().map(|(index, (state, id))| {
            let mut shown = shown(state);
            shown["id"] = id.as_str().into();
            // As the user sees them, from the first one on.
            shown["position"] = (100.5 - f64::from(u32::try_from(index).unwrap())).into();
            shown
        });
        Some(json!({ "issue": { "team": { "states": { "nodes": states.collect::<Vec<_>>() } } } }))
    } else {
        let issue = variables["id"].as_str().unwrap();
        let comments = board.comments.iter().filter(|(on, _)| on == issue).map(|(_, comment)| said(comment));
        Some(json!({ "issue": { "comments": { "nodes": comments.collect::<Vec<_>>() } } }))
    };
    let refused = json!([{ "message": "No", "extensions": { "type": "invalid input" } }]);
    let body = answered.map_or_else(|| json!({ "errors": refused }), |data| json!({ "data": data }));
    (200, limits(2400), body)
}

fn issues(board: &Board, variables: &Value) -> Value {
    let filter = &variables["filter"];
    let found: Vec<_> = board.issues.iter().filter(|issue| matches(issue, filter)).cloned().collect();
    let (found, next) = match filter.get("id") {
        Some(_) => (found, None),
        None => board.paged(found, variables["after"].as_str()),
    };
    let nodes: Vec<_> = found.iter().map(|issue| read(board, issue)).collect();
    json!({ "issues": { "nodes": nodes, "pageInfo": { "hasNextPage": next.is_some(), "endCursor": next } } })
}

fn matches(issue: &Issue, filter: &Value) -> bool {
    filter.as_object().unwrap().iter().all(|(field, wanted)| match field.as_str() {
        "and" => wanted.as_array().unwrap().iter().all(|one| matches(issue, one)),
        "or" => wanted.as_array().unwrap().iter().any(|one| matches(issue, one)),
        "id" => is_in(wanted, &issue.id) || is_in(wanted, &issue.key),
        "state" => is_in(&wanted["type"], kind(&issue.state)),
        "updatedAt" => wanted["gte"].as_str().unwrap().starts_with("-PT"),
        "project" => is_same(&wanted["name"], &issue.projects[1]),
        "team" => is_same(wanted.get("key").unwrap_or(&Value::Null), &issue.projects[0]),
        "labels" => issue.labels.iter().any(|label| is_same(&wanted["some"]["name"], label)),
        "assignee" => issue.is_mine == wanted["isMe"]["eq"],
        _ => panic!("unknown field {field}"),
    })
}

fn is_in(wanted: &Value, value: &str) -> bool {
    wanted["in"].as_array().unwrap().iter().any(|one| one == value)
}

fn is_same(wanted: &Value, value: &str) -> bool {
    wanted["eqIgnoreCase"].as_str().is_some_and(|wanted| wanted.eq_ignore_ascii_case(value))
}

fn kind(state: &IssueState) -> &'static str {
    match state.name.as_str() {
        "Ideas" => "backlog",
        "Todo" => "unstarted",
        "Done" => "completed",
        _ => "started",
    }
}

fn shown(state: &IssueState) -> Value {
    json!({ "name": state.name, "type": kind(state) })
}

fn read(board: &Board, issue: &Issue) -> Value {
    let labels: Vec<_> = issue.labels.iter().map(|name| json!({ "name": name })).collect();
    let newest = board.comments.iter().rfind(|(on, _)| *on == issue.id);
    let newest: Vec<_> = newest.map(|(_, comment)| json!({ "id": comment.id })).into_iter().collect();
    json!({
        "id": issue.id,
        "identifier": issue.key,
        "url": format!("https://linear.app/acme/issue/{}/a-title", issue.key),
        "title": issue.title,
        "description": issue.text,
        "updatedAt": issue.version,
        "priority": 2,
        "priorityLabel": issue.priority,
        "state": shown(&issue.state),
        "team": { "key": "WEB", "name": "WEB" },
        "project": { "name": "Website" },
        "assignee": issue.is_mine.then(|| json!({ "id": ME })),
        "labels": { "nodes": labels },
        "comments": { "nodes": newest },
        "trashed": null,
    })
}

fn said(comment: &IssueComment) -> Value {
    let id = if comment.is_own { ME } else { "user-other" };
    json!({
        "id": comment.id,
        "body": comment.text,
        "createdAt": "2026-01-01T00:00:00.000Z",
        "user": { "id": id, "displayName": comment.author },
        "botActor": null,
        "externalUser": null,
    })
}

fn comment(board: &mut Board, input: &Value) -> Option<Value> {
    let text = |name: &str| input[name].as_str().unwrap().to_owned();
    let id = text("id");
    if board.comments.iter().any(|(_, comment)| comment.id == id) {
        return None;
    }
    let comment =
        IssueComment { id: id.clone(), author: "Me".into(), is_own: true, text: text("body"), at_ms: 0 };
    board.comments.push((text("issueId"), comment));
    Some(json!({ "commentCreate": { "success": true, "comment": { "id": id } } }))
}
