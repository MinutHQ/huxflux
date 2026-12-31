use crate::support::{
    World, connect, form, mcp,
    official::{event_message, task_message},
    rights,
    stream::Stream,
};
use huxflux_kernel::OutsideRequestId;
use huxflux_testkit::Client;
use serde_json::{Value, json};

const LISTEN: &str = "subscriptions/listen";

async fn listen(client: &Client, wanted: Value) -> (Stream, Value) {
    let extensions = json!({ "io.modelcontextprotocol/tasks": {} });
    let params = json!({
        "notifications": wanted,
        "_meta": { "io.modelcontextprotocol/clientCapabilities": { "extensions": extensions } },
    });
    let mut stream = Stream::open(client, LISTEN, params).await;
    let first = notification(&mut stream, "subscriptions/acknowledged").await;
    let agreed = first["notifications"].clone();
    task_message("TaskSubscriptionAcknowledgedNotifications", &agreed);
    (stream, agreed)
}

async fn notification(stream: &mut Stream, what: &str) -> Value {
    let message = stream.next().await.unwrap();
    assert_eq!(message["method"], json!(format!("notifications/{what}")), "{message}");
    assert_eq!(message["params"]["_meta"]["io.modelcontextprotocol/subscriptionId"], json!("s"));
    message["params"].clone()
}

async fn task(stream: &mut Stream) -> Value {
    let task = notification(stream, "tasks").await;
    task_message("TaskStatusNotificationParams", &task);
    task
}

#[tokio::test]
async fn a_client_hears_of_a_question_and_of_the_end_without_asking() {
    let mut world = World::new().await;
    world.follow_along();
    let client = world.serve().await;
    let (id, turn) = world.working("Go").await;
    let (mut stream, agreed) = listen(&client, json!({ "taskIds": [id, id] })).await;
    assert_eq!(agreed, json!({ "taskIds": [id] }));
    assert_eq!(task(&mut stream).await["status"], json!("working"));
    let question = world.asks(turn, form("Which one?")).await.to_string();
    let asking = task(&mut stream).await;
    assert_eq!(asking["status"], json!("input_required"));
    assert_eq!(asking["inputRequests"][&question]["params"]["message"], json!("Which one?"));
    let answers = json!({ &question: { "action": "accept", "content": { "name": "blue" } } });
    mcp(&client, "tasks/update", json!({ "taskId": id, "inputResponses": answers }), true).await;
    assert_eq!(task(&mut stream).await["status"], json!("working"));
    world.finish(turn, "Blue it is.").await;
    let mut done = task(&mut stream).await;
    let (_, asked) = mcp(&client, "tasks/get", json!({ "taskId": id }), true).await;
    assert_eq!(done["result"]["structuredContent"]["result"], json!("Blue it is."));
    done.as_object_mut().unwrap().remove("_meta");
    for (field, value) in done.as_object().unwrap() {
        assert_eq!(value, &asked[field], "the same as for one who asks");
    }
    stream.expect_end().await;
}

#[tokio::test]
async fn nobody_hears_of_the_tasks_of_others() {
    let mut world = World::new().await;
    let client = world.serve().await;
    let (_, theirs) = connect(&world.hub, rights(world.machine)).await;
    let (id, _) = world.working("Go").await;
    let wanted = json!({ "taskIds": [id, OutsideRequestId::generate(), "x"], "toolsListChanged": true });
    let (mut stream, agreed) = listen(&world.client(&theirs).await, wanted).await;
    assert_eq!(agreed, json!({}));
    stream.expect_end().await;

    let (_, refusal) = mcp(&client, LISTEN, json!({ "notifications": { "taskIds": [id] } }), false).await;
    assert_eq!(refusal["code"], json!(-32021), "it has to know tasks");
    for wrong in [json!({}), json!({ "notifications": { "taskIds": "x" } })] {
        assert_eq!(mcp(&client, LISTEN, wrong, true).await.1["code"], json!(-32602));
    }
}

#[tokio::test]
async fn it_ends_with_the_key_and_has_a_limit() {
    let mut world = World::new().await;
    world.follow_along();
    let client = world.serve().await;
    let (id, _) = world.working("Go").await;
    let mut open = Vec::new();
    for _ in 0..50 {
        open.push(listen(&client, json!({ "taskIds": [id] })).await.0);
    }
    let (_, refusal) = mcp(&client, LISTEN, json!({ "notifications": { "taskIds": [id] } }), true).await;
    event_message("ResourceExhaustedError", &refusal);
    world.take_back().await;
    let mut stream = open.remove(0);
    assert_eq!(task(&mut stream).await["status"], json!("working"));
    stream.expect_end().await;
}
