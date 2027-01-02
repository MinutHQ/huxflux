use crate::support::{World, connect, form, mcp, rights};
use huxflux_kernel::OutsideRequestId;
use huxflux_protocol::{Failure, Outcome};
use serde_json::{Value, json};

fn start() -> Value {
    json!({ "name": "start_work", "arguments": { "text": "Go", "title": "fixer" } })
}

#[tokio::test]
async fn work_is_a_task_only_for_who_knows_tasks() {
    let mut world = World::new().await;
    let client = world.serve().await;
    let (_, plain) = mcp(&client, "tools/call", start(), false).await;
    assert_eq!((&plain["resultType"], &plain["taskId"]), (&json!("complete"), &Value::Null));
    let id = plain["structuredContent"]["id"].clone();
    let (status, refusal) = mcp(&client, "tasks/get", json!({ "taskId": id }), false).await;
    let needed = &refusal["data"]["requiredCapabilities"]["extensions"];
    assert_eq!((status, &refusal["code"]), (400, &json!(-32021)));
    assert_eq!(needed, &json!({ "io.modelcontextprotocol/tasks": {} }));

    let (_, task) = mcp(&client, "tools/call", start(), true).await;
    assert_eq!((&task["resultType"], &task["status"]), (&json!("task"), &json!("working")));
    assert_eq!((&task["ttlMs"], task["pollIntervalMs"].is_u64()), (&Value::Null, true));
    world.prepare().await;
    let (_, found) = mcp(&client, "tasks/get", json!({ "taskId": task["taskId"] }), true).await;
    assert_eq!((&found["resultType"], &found["createdAt"]), (&json!("complete"), &task["createdAt"]));
}

#[tokio::test]
async fn a_task_asks_and_ends_with_the_result_of_the_tool() {
    let mut world = World::new().await;
    let client = world.serve().await;
    let (id, turn) = world.working("Go").await;
    let question = world.asks(turn, form("Which one?")).await.to_string();
    let get = async || mcp(&client, "tasks/get", json!({ "taskId": id }), true).await.1;
    let asking = get().await;
    assert_eq!(asking["status"], json!("input_required"));
    let asked = &asking["inputRequests"][&question];
    assert_eq!(
        (&asked["method"], &asked["params"]["message"]),
        (&json!("elicitation/create"), &json!("Which one?"))
    );

    let update = async |answers: Value| {
        mcp(&client, "tasks/update", json!({ "taskId": id, "inputResponses": answers }), true).await
    };
    let (_, wrong) = update(json!({ &question: { "action": "maybe" } })).await;
    assert_eq!(wrong["code"], json!(-32602));
    let accept = json!({ &question: { "action": "accept", "content": { "name": "blue" } }, "other": {} });
    for _ in 0..2 {
        assert_eq!(update(accept.clone()).await.0, 200, "an answer to nothing is ignored");
    }
    assert_eq!(get().await["status"], json!("working"));
    world.finish(turn, "Blue it is.").await;
    let done = get().await;
    assert_eq!((&done["status"], &done["result"]["isError"]), (&json!("completed"), &json!(false)));
    assert_eq!(done["result"]["structuredContent"]["result"], json!("Blue it is."));
}

#[tokio::test]
async fn failed_work_is_a_result_and_stopped_work_has_none() {
    let mut world = World::new().await;
    let client = world.serve().await;
    let (id, turn) = world.working("Go").await;
    let failure = Failure { code: "x".into(), message: "No.".into() };
    world.end(turn, Outcome::Failed(failure)).await;
    let (_, failed) = mcp(&client, "tasks/get", json!({ "taskId": id }), true).await;
    assert_eq!((&failed["status"], &failed["result"]["isError"]), (&json!("completed"), &json!(true)));
    let (_, task) = mcp(&client, "tools/call", start(), true).await;
    assert_eq!(mcp(&client, "tasks/cancel", json!({ "taskId": task["taskId"] }), true).await.0, 200);
    let (_, stopped) = mcp(&client, "tasks/get", json!({ "taskId": task["taskId"] }), true).await;
    assert_eq!((&stopped["status"], &stopped["result"]), (&json!("cancelled"), &Value::Null));
}

#[tokio::test]
async fn tasks_of_others_dont_exist() {
    let mut world = World::new().await;
    let (_, theirs) = connect(&world.hub, rights(world.machine)).await;
    let other = world.client(&theirs).await;
    let (id, _) = world.working("Go").await;
    for method in ["tasks/get", "tasks/update", "tasks/cancel"] {
        for id in [id.to_string(), OutsideRequestId::generate().to_string(), "../x".into()] {
            let params = json!({ "taskId": id, "inputResponses": {} });
            assert_eq!(mcp(&other, method, params, true).await.1["code"], json!(-32602), "{method}");
        }
    }
    assert_eq!(world.state(id).await, huxflux_connections::State::Working);
}
