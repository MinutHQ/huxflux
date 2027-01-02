use std::time::Duration;

use crate::support::{World, connect, form, permission, rights};
use huxflux_access::Rights;
use huxflux_connections::State;
use huxflux_kernel::{AgentId, OutsideRequestId};
use huxflux_protocol::{Failure, Outcome};
use huxflux_testkit::Client;
use reqwest::{Method, Response};
use serde_json::{Value, json};
use tokio::time::timeout;

async fn a2a(client: &Client, method: Method, path: &str, body: Value) -> (u16, Value) {
    let request = client.request(method, &format!("/a2a/{path}")).header("a2a-version", "1.0");
    let request = if body.is_null() { request } else { request.json(&body) };
    let answer = request.send().await.unwrap();
    (answer.status().as_u16(), answer.json().await.unwrap_or_default())
}

async fn get(client: &Client, path: &str) -> (u16, Value) {
    a2a(client, Method::GET, path, Value::Null).await
}

fn message(id: &str, text: &str, mut more: Value) -> Value {
    let mut message = json!({ "messageId": id, "role": "ROLE_USER", "parts": [{ "text": text }] });
    message.as_object_mut().unwrap().append(more.as_object_mut().unwrap());
    json!({ "message": message, "configuration": { "returnImmediately": true } })
}

async fn send(client: &Client, id: &str, text: &str, more: Value) -> (u16, Value) {
    let (status, answer) = a2a(client, Method::POST, "message:send", message(id, text, more)).await;
    (status, if status == 200 { answer["task"].clone() } else { answer["error"].clone() })
}

fn reason(answer: &Value) -> &str {
    let error = if answer["error"].is_null() { answer } else { &answer["error"] };
    error["details"][0]["reason"].as_str().unwrap()
}

struct Stream {
    response: Response,
    text: String,
}

impl Stream {
    async fn open(client: &Client, path: &str, body: Value) -> Self {
        let request = client.request(Method::POST, &format!("/a2a/{path}")).header("a2a-version", "1.0");
        let response = request.json(&body).send().await.unwrap();
        assert_eq!(response.headers()["content-type"], "text/event-stream");
        Self { response, text: String::new() }
    }

    /// `None` once the hub has closed it.
    async fn next(&mut self) -> Option<Value> {
        loop {
            if let Some((frame, rest)) = self.text.split_once("\n\n") {
                let data = frame.lines().find_map(|line| line.strip_prefix("data: ")).unwrap();
                let data = serde_json::from_str(data).unwrap();
                self.text = rest.into();
                return Some(data);
            }
            let chunk = timeout(Duration::from_secs(10), self.response.chunk()).await.unwrap().ok()??;
            self.text.push_str(std::str::from_utf8(&chunk).unwrap());
        }
    }

    /// Whether it still waits for its turn depends on the moment.
    async fn after_waiting(&mut self) -> Value {
        loop {
            let news = self.next().await.unwrap();
            if news["statusUpdate"]["status"]["state"] != "TASK_STATE_WORKING" {
                return news;
            }
        }
    }
}

#[tokio::test]
async fn the_card_tells_strangers_nothing_and_a_connection_what_it_may_use() {
    let world = World::new().await;
    let address = world.address().await;
    let stranger = Client::new(&address, None);
    let answer = stranger.request(Method::GET, "/.well-known/agent-card.json").send().await.unwrap();
    let card: Value = answer.json().await.unwrap();
    assert_eq!(card["supportedInterfaces"][0]["url"], json!(format!("{address}/a2a")));
    assert_eq!(card["skills"].as_array().unwrap().len(), 1);
    assert!(!card.to_string().contains("laptop"), "{card}");
    assert_eq!(get(&stranger, "extendedAgentCard").await.0, 401);

    let client = world.serve().await;
    let (_, own) = get(&client, "extendedAgentCard").await;
    assert!(own.to_string().contains("laptop"), "{own}");
    assert_eq!(own["skills"].as_array().unwrap().len(), 3);
    world.allow(Rights { projects: false, ..rights(world.machine) }).await;
    assert_eq!(get(&client, "extendedAgentCard").await.1["skills"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn a_message_starts_a_task_once_and_waits_for_its_end() {
    let mut world = World::new().await;
    let client = world.serve().await;
    world.follow_along();
    let (status, first) = send(&client, "m1", "Fix it", json!({})).await;
    assert_eq!((status, &first["status"]["state"]), (200, &json!("TASK_STATE_WORKING")), "{first}");
    let (_, again) = send(&client, "m1", "Fix it", json!({})).await;
    assert_eq!(again["id"], first["id"], "a lost answer starts nothing twice");
    let (status, other) = send(&client, "m1", "Something else", json!({})).await;
    assert_eq!((status, reason(&other)), (409, "KEY_REUSED"));

    world.prepare().await;
    let turn = world.started().await.turn;
    let mut patient = message("m1", "Fix it", json!({}));
    patient["configuration"] = json!({});
    let waits = a2a(&client, Method::POST, "message:send", patient);
    let (answer, ()) = tokio::join!(waits, world.finish(turn, "Fixed."));
    let task = &answer.1["task"];
    assert_eq!(task["status"]["state"], json!("TASK_STATE_COMPLETED"));
    assert_eq!(task["artifacts"][0]["parts"][0]["text"], json!("Fixed."));

    let (_, more) = send(&client, "m2", "Now the docs", json!({ "contextId": first["contextId"] })).await;
    assert_eq!(more["contextId"], first["contextId"]);
    assert_ne!(more["id"], first["id"], "an ended task stays as it is");
}

#[tokio::test]
async fn a_task_asks_and_a_message_answers() {
    let mut world = World::new().await;
    let client = world.serve().await;
    let (id, turn) = world.working("Go").await;
    world.asks(turn, form("Which one?")).await;
    let (_, asking) = get(&client, &format!("tasks/{id}")).await;
    assert_eq!(asking["status"]["state"], json!("TASK_STATE_INPUT_REQUIRED"));
    let parts = &asking["status"]["message"]["parts"];
    assert_eq!((&parts[0]["text"], parts[1]["data"]["schema"].is_object()), (&json!("Which one?"), true));

    let wrong = json!({ "taskId": id, "contextId": AgentId::generate() });
    assert_eq!(send(&client, "m0", "blue", wrong).await.0, 400);
    let (_, answered) = send(&client, "m1", "blue", json!({ "taskId": id })).await;
    assert_eq!(answered["status"]["state"], json!("TASK_STATE_WORKING"));
    world.asks(turn, permission()).await;
    let (_, waiting) = get(&client, &format!("tasks/{id}")).await;
    assert_eq!(waiting["status"]["state"], json!("TASK_STATE_AUTH_REQUIRED"));
    assert!(!waiting.to_string().contains("rm x"), "what the user is asked stays with the user");
}

#[tokio::test]
async fn the_end_of_a_task_has_the_state_of_the_work() {
    let mut world = World::new().await;
    let client = world.serve().await;
    let (failing, turn) = world.working("Go").await;
    world.end(turn, Outcome::Failed(Failure { code: "x".into(), message: "No.".into() })).await;
    world.refresh().await;
    let (_, failed) = get(&client, &format!("tasks/{failing}")).await;
    assert_eq!(failed["status"]["state"], json!("TASK_STATE_FAILED"));
    assert_eq!(failed["status"]["message"]["parts"][0]["text"], json!("No."));
    let cancel = format!("tasks/{failing}:cancel");
    let (status, refused) = a2a(&client, Method::POST, &cancel, json!({ "id": failing })).await;
    assert_eq!((status, reason(&refused)), (400, "TASK_NOT_CANCELABLE"));

    let (_, task) = send(&client, "m", "Go", json!({})).await;
    let id = task["id"].as_str().unwrap();
    let (status, stopped) = a2a(&client, Method::POST, &format!("tasks/{id}:cancel"), Value::Null).await;
    assert_eq!((status, &stopped["status"]["state"]), (200, &json!("TASK_STATE_CANCELED")));
    let (status, late) = send(&client, "m2", "More", json!({ "taskId": id })).await;
    assert_eq!((status, reason(&late)), (400, "UNSUPPORTED_OPERATION"));
    let subscribe = a2a(&client, Method::POST, &format!("tasks/{id}:subscribe"), Value::Null).await;
    assert_eq!((subscribe.0, reason(&subscribe.1)), (400, "UNSUPPORTED_OPERATION"));
}

#[tokio::test]
async fn a_list_has_pages_and_filters() {
    let mut world = World::new().await;
    let client = world.serve().await;
    let mut ids = Vec::new();
    for number in 0..3 {
        world.hub.store.clock.advance(Duration::from_secs(1));
        ids.push(send(&client, &format!("m{number}"), "Go", json!({})).await.1["id"].clone());
    }
    ids.reverse();
    let (_, first) = get(&client, "tasks?pageSize=2&timelineLength=1").await;
    assert_eq!((&first["totalSize"], &first["pageSize"]), (&json!(3), &json!(2)));
    let next = first["nextPageToken"].as_str().unwrap();
    let (_, second) = get(&client, &format!("tasks?pageSize=2&pageToken={next}")).await;
    let shown: Vec<_> = [&first, &second].iter().flat_map(|page| page["tasks"].as_array().unwrap()).collect();
    assert_eq!(shown.iter().map(|task| task["id"].clone()).collect::<Vec<_>>(), ids);
    assert_eq!(second["nextPageToken"], json!(""));
    for (query, total) in [
        ("status=TASK_STATE_WORKING", 3),
        ("status=TASK_STATE_AUTH_REQUIRED", 0),
        ("status=TASK_STATE_REJECTED", 0),
        ("contextId=x", 0),
        ("statusTimestampAfter=2100-01-01T00:00:00Z", 0),
    ] {
        assert_eq!(get(&client, &format!("tasks?{query}")).await.1["totalSize"], json!(total), "{query}");
    }
    for query in ["pageSize=x", "pageToken=x", "pageToken=1.x", "statusTimestampAfter=x"] {
        assert_eq!(get(&client, &format!("tasks?{query}")).await.0, 400, "{query}");
    }
    for _ in 0..3 {
        world.prepare().await;
    }
    let turn = world.started().await.turn;
    world.asks(turn, permission()).await;
    world.refresh().await;
    let (_, waiting) = get(&client, "tasks?status=TASK_STATE_AUTH_REQUIRED").await;
    assert_eq!(waiting["totalSize"], json!(1), "{waiting}");
    assert_eq!(get(&client, "tasks?status=TASK_STATE_WORKING").await.1["totalSize"], json!(2));
}

#[tokio::test]
async fn a_stream_tells_each_change_until_the_end() {
    let mut world = World::new().await;
    let client = world.serve().await;
    world.follow_along();
    let mut stream = Stream::open(&client, "message:stream", message("m", "Go", json!({}))).await;
    let task = stream.next().await.unwrap()["task"].clone();
    assert_eq!(task["status"]["state"], json!("TASK_STATE_WORKING"));
    world.prepare().await;
    let turn = world.started().await.turn;
    world.asks(turn, form("Which one?")).await;
    let asking = stream.after_waiting().await["statusUpdate"].clone();
    assert_eq!((&asking["taskId"], &asking["contextId"]), (&task["id"], &task["contextId"]));
    assert_eq!(asking["status"]["state"], json!("TASK_STATE_INPUT_REQUIRED"));
    assert_eq!(stream.next().await, None, "it is the caller's turn now");

    let answer = message("m2", "blue", json!({ "taskId": task["id"] }));
    let mut stream = Stream::open(&client, "message:stream", answer).await;
    assert_eq!(stream.next().await.unwrap()["task"]["status"]["state"], json!("TASK_STATE_WORKING"));
    world.finish(turn, "Blue.").await;
    let made = stream.after_waiting().await;
    assert_eq!(made["artifactUpdate"]["artifact"]["parts"][0]["text"], json!("Blue."));
    let ended = stream.next().await.unwrap();
    assert_eq!(ended["statusUpdate"]["status"]["state"], json!("TASK_STATE_COMPLETED"));
    assert_eq!(stream.next().await, None);
}

#[tokio::test]
async fn a_stream_ends_when_the_key_is_taken_back() {
    let world = World::new().await;
    let client = world.serve().await;
    world.follow_along();
    let mut stream = Stream::open(&client, "message:stream", message("m", "Go", json!({}))).await;
    stream.next().await.unwrap();
    world.take_back().await;
    let last = stream.next().await.unwrap();
    assert_eq!(last["error"]["status"], json!("PERMISSION_DENIED"), "{last}");
    assert_eq!(stream.next().await, None);
    let (status, _) = send(&client, "m2", "Go", json!({})).await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn tasks_of_others_dont_exist() {
    let mut world = World::new().await;
    let (_, theirs) = connect(&world.hub, rights(world.machine)).await;
    let other = world.client(&theirs).await;
    let (id, _) = world.working("Go").await;
    let context = world.load(id).await.request.agent;
    for id in [id.to_string(), OutsideRequestId::generate().to_string(), "x".into()] {
        for (method, path, body) in [
            (Method::GET, format!("tasks/{id}"), Value::Null),
            (Method::POST, format!("tasks/{id}:cancel"), json!({})),
            (Method::POST, format!("tasks/{id}:subscribe"), json!({})),
            (Method::POST, "message:send".into(), message("m", "Go", json!({ "taskId": id }))),
            (Method::GET, format!("tasks/{id}/pushNotificationConfigs"), Value::Null),
            (Method::GET, format!("tasks/{id}/pushNotificationConfigs/x"), Value::Null),
            (Method::DELETE, format!("tasks/{id}/pushNotificationConfigs/x"), Value::Null),
            (
                Method::POST,
                format!("tasks/{id}/pushNotificationConfigs"),
                json!({ "url": "http://127.0.0.1/x" }),
            ),
        ] {
            let (status, answer) = a2a(&other, method, &path, body).await;
            assert_eq!((status, reason(&answer)), (404, "TASK_NOT_FOUND"), "{path}");
        }
    }
    assert_eq!(send(&other, "m", "Go", json!({ "contextId": context })).await.0, 404);
    assert_eq!(get(&other, "tasks").await.1["tasks"], json!([]));
    assert_eq!(world.state(id).await, State::Working);
}

#[tokio::test]
async fn what_is_wrong_is_refused_and_starts_nothing() {
    let world = World::new().await;
    let client = world.serve().await;
    let old = client.request(Method::GET, "/a2a/tasks").send().await.unwrap();
    assert_eq!(old.status(), 400);
    assert_eq!(reason(&old.json().await.unwrap()), "VERSION_NOT_SUPPORTED");
    let by_address = client.request(Method::GET, "/a2a/tasks?A2A-Version=1.0").send().await.unwrap();
    assert_eq!(by_address.status(), 200);

    let file = json!({ "parts": [{ "raw": "eA==" }] });
    for (id, text, more, status) in [
        ("1", "x", file, 400),
        ("2", "", json!({}), 400),
        ("3", "x", json!({ "metadata": { "huxflux/rights": "all" } }), 400),
        ("4", "x", json!({ "metadata": { "huxflux/machine": "other" } }), 403),
        ("5", "x", json!({ "metadata": { "huxflux/harness": "codex" } }), 403),
        ("6", "x", json!({ "metadata": { "huxflux/hops": 6 } }), 403),
        ("7", &"x".repeat(100_001), json!({}), 400),
        (&"8".repeat(300), "x", json!({}), 400),
        ("9", &"x".repeat(2_000_000), json!({}), 413),
    ] {
        let (found, answer) = a2a(&client, Method::POST, "message:send", message(id, text, more)).await;
        assert_eq!(found, status, "{} {answer}", id.len());
    }
    assert_eq!(a2a(&client, Method::POST, "message:send", json!([1])).await.0, 400);
    assert_eq!(get(&client, "tasks").await.1["totalSize"], json!(0));
}

/// It has only so many places, and what it doesn't read costs the hub nothing.
#[tokio::test]
async fn who_never_reads_takes_only_its_own_places() {
    let mut world = World::new().await;
    let (_, theirs) = connect(&world.hub, rights(world.machine)).await;
    let (client, other) = (world.serve().await, world.client(&theirs).await);
    let (id, _) = world.working("Go").await;
    let path = format!("tasks/{id}:subscribe");
    let mut open = Vec::new();
    for _ in 0..16 {
        open.push(Stream::open(&client, &path, json!({})).await);
    }
    let (status, refused) = a2a(&client, Method::POST, &path, json!({})).await;
    assert_eq!((status, reason(&refused)), (429, "TOO_MANY_OPEN"));
    let mut patient = message("late", "Go", json!({}));
    patient["configuration"] = json!({});
    for path in ["message:send", "message:stream"] {
        assert_eq!(a2a(&client, Method::POST, path, patient.clone()).await.0, 429);
    }
    assert_eq!(get(&client, "tasks").await.1["totalSize"], json!(1), "what is refused starts nothing");
    let (status, started) = send(&other, "m", "Go", json!({})).await;
    assert_eq!(status, 200);
    let theirs = started["id"].as_str().unwrap();
    let mut open = Vec::new();
    for _ in 0..16 {
        open.push(Stream::open(&other, &format!("tasks/{theirs}:subscribe"), json!({})).await);
    }
    let cancel = a2a(&other, Method::POST, &format!("tasks/{theirs}:cancel"), json!({})).await;
    assert_eq!(cancel.0, 200, "stopping needs no place");
}
