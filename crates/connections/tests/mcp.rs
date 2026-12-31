use crate::support::{World, connect, form, mcp, permission, rights, tool};
use huxflux_access::Rights;
use huxflux_artifacts::{NewVersion, ReceivedFile, publish_artifact};
use huxflux_files::{Who, save_file};
use huxflux_kernel::AgentId;
use huxflux_policy::{Caller, Subject};
use huxflux_protocol::{ANSWER, GiveAnswer, Outcome, STOP_TURN, StopTurn};
use huxflux_testkit::Client;
use reqwest::Method;
use serde_json::{Value, json};

async fn refused(client: &Client, name: &str, arguments: Value) -> Value {
    let (_, mut result) =
        mcp(client, "tools/call", json!({ "name": name, "arguments": arguments }), false).await;
    assert_eq!(result["isError"], json!(true), "{result}");
    result["structuredContent"]["code"].take()
}

#[tokio::test]
async fn an_agent_gives_work_follows_it_and_reads_the_result() {
    let mut world = World::new().await;
    let client = world.serve().await;
    let started =
        tool(&client, "start_work", json!({ "text": "Fix it", "title": "fixer", "key": "1" })).await;
    let again = tool(&client, "start_work", json!({ "text": "Fix it", "title": "fixer", "key": "1" })).await;
    assert_eq!((&started["state"], &started["id"]), (&json!("working"), &again["id"]));
    let id = started["id"].clone();
    world.prepare().await;
    let turn = world.started().await.turn;
    let question = world.asks(turn, form("Which one?")).await;
    let asking = tool(&client, "get_request", json!({ "request": id, "wait_seconds": 50 })).await;
    assert_eq!(
        (&asking["state"], &asking["questions"][0]["text"]),
        (&json!("input_required"), &json!("Which one?"))
    );
    let answer = json!({ "request": id, "question": question, "answer": { "name": "blue" } });
    assert_eq!(tool(&client, "answer", answer).await["state"], json!("working"));
    world.runner.expect::<GiveAnswer>(ANSWER).await;
    world.finish(turn, "Fixed.").await;
    let done = tool(&client, "get_request", json!({ "request": id })).await;
    assert_eq!((&done["state"], &done["result"]), (&json!("completed"), &json!("Fixed.")));
    let more = tool(&client, "send_message", json!({ "request": id, "text": "Now test it" })).await;
    let all = tool(&client, "get_request", json!({})).await;
    let ids: Vec<_> = all["requests"].as_array().unwrap().iter().map(|one| &one["id"]).collect();
    assert_eq!(ids, [&more["id"], &id], "the newest first");
    let turn = world.started().await.turn;
    tool(&client, "stop_request", json!({ "request": more["id"] })).await;
    let (command, _) = world.runner.expect::<StopTurn>(STOP_TURN).await;
    world.runner.done(command, &()).await;
    world.end(turn, Outcome::Stopped).await;
    let stopped = tool(&client, "get_request", json!({ "request": more["id"] })).await;
    assert_eq!(stopped["state"], json!("cancelled"));
}

#[tokio::test]
async fn it_learns_what_it_may_use_and_nothing_else() {
    let world = World::new().await;
    let client = world.serve().await;
    let options = tool(&client, "get_options", json!({})).await;
    assert_eq!((&options["workers_at_once"], &options["tokens_left"]), (&json!(3), &json!(100)));
    assert_eq!(options["machines"][0]["name"], json!("laptop"));
    let (_, found) = mcp(&client, "tools/list", json!({}), false).await;
    assert!(found.to_string().contains("project"));
    world.allow(Rights { projects: false, ..rights(world.machine) }).await;
    let (_, found) = mcp(&client, "tools/list", json!({}), false).await;
    assert!(!found.to_string().contains("project"));
    let refusal = refused(&client, "start_work", json!({ "text": "x", "kind": "project" })).await;
    assert_eq!(refusal, json!("projects_not_allowed"));
}

#[tokio::test]
async fn nobody_reaches_the_work_of_others() {
    let mut world = World::new().await;
    let client = world.serve().await;
    let (_, theirs) = connect(&world.hub, rights(world.machine)).await;
    let other = world.client(&theirs).await;
    let (id, turn) = world.working("Go").await;
    let question = world.asks(turn, form("Which one?")).await;
    for (name, arguments) in [
        ("get_request", json!({ "request": id })),
        ("get_request", json!({ "request": id, "wait_seconds": 50 })),
        ("send_message", json!({ "request": id, "text": "Stop that" })),
        ("answer", json!({ "request": id, "question": question, "answer": {} })),
        ("stop_request", json!({ "request": id })),
    ] {
        assert_eq!(refused(&other, name, arguments).await, json!("request_not_found"), "{name}");
    }
    assert_eq!(tool(&other, "get_request", json!({})).await, json!({ "requests": [] }));

    let agent = world.load(id).await.request.agent;
    let artifact = made(&world, agent).await;
    let read = json!({ "artifact": artifact });
    assert_eq!(tool(&client, "read_artifact", read.clone()).await["content"], json!("# Done"));
    assert_eq!(refused(&other, "read_artifact", read).await, json!("artifact_not_found"));
    let (_, listed) = mcp(&client, "resources/list", json!({}), false).await;
    let uri = listed["resources"][0]["uri"].clone();
    let (_, content) = mcp(&client, "resources/read", json!({ "uri": uri }), false).await;
    assert_eq!(content["contents"][0]["text"], json!("# Done"));
    let (_, none) = mcp(&other, "resources/list", json!({}), false).await;
    assert_eq!(none["resources"], json!([]));
    let (_, refusal) = mcp(&other, "resources/read", json!({ "uri": uri }), false).await;
    assert_eq!(refusal["data"]["code"], json!("artifact_not_found"));
    let shown = tool(&client, "get_request", json!({ "request": id })).await;
    assert_eq!(shown["artifacts"][0]["id"], json!(artifact));
}

async fn made(world: &World, agent: AgentId) -> huxflux_kernel::ArtifactId {
    let (from, store) = (Who::Machine(world.machine), world.hub.files.clone());
    let caller = Caller::Agent(Subject { agent, project: None });
    let publish = move |tx: &mut huxflux_store::Tx<'_>| {
        let hash = save_file(tx, &store, b"# Done", from, "upload")?.hash;
        let files = vec![ReceivedFile { path: "notes.md".into(), hash }];
        let (title, text) = (Some("Notes".into()), Some("What was done".into()));
        publish_artifact(tx, caller, &NewVersion { title, text, files, ..NewVersion::default() })
    };
    world.run(publish).await.unwrap().id
}

#[tokio::test]
async fn a_permission_stays_with_the_user() {
    let mut world = World::new().await;
    let client = world.serve().await;
    let (id, turn) = world.working("Go").await;
    let question = world.asks(turn, permission()).await;
    let shown = tool(&client, "get_request", json!({ "request": id })).await;
    assert_eq!((&shown["state"], &shown["questions"]), (&json!("working"), &Value::Null));
    assert!(shown["waits_for"].as_str().unwrap().contains("user"), "{shown}");
    assert!(!shown.to_string().contains("rm x"), "it isn't told what the user is asked");
    let yes = json!({ "request": id, "question": question, "answer": { "choice": "yes" } });
    assert_eq!(refused(&client, "answer", yes).await, json!("question_not_found"));
}

#[tokio::test]
async fn a_key_that_was_taken_back_ends_also_what_waits() {
    let mut world = World::new().await;
    let client = world.serve().await;
    let (id, _) = world.working("Go").await;
    let call = json!({ "name": "get_request", "arguments": { "request": id, "wait_seconds": 50 } });
    let waiting = mcp(&client, "tools/call", call, false);
    let revoke = async {
        tokio::task::yield_now().await;
        world.take_back().await;
    };
    let ((status, answer), ()) = tokio::join!(waiting, revoke);
    // The key may have been gone before the call arrived.
    let is_told = answer["structuredContent"]["code"] == json!("connection_removed");
    assert!(status == 401 || is_told, "{status} {answer}");
    let response = client.request(Method::POST, "/mcp").body("{}").send().await.unwrap();
    assert_eq!(response.status(), 401);
    assert_eq!(response.headers()["www-authenticate"], "Bearer");
}

#[tokio::test]
async fn only_a_key_of_a_connection_opens_the_door() {
    let world = World::new().await;
    let (_, machine) = world.hub.pair_with_token().await;
    for wrong in ["", "x", &machine, &world.key.replace("con", "dev")] {
        let client = world.client(wrong).await;
        let response = client.request(Method::POST, "/mcp").body("{}").send().await.unwrap();
        assert_eq!(response.status(), 401, "{wrong}");
    }
    let client = world.serve().await;
    assert_eq!(client.request(Method::GET, "/mcp").send().await.unwrap().status(), 405);
}

#[tokio::test]
async fn wrong_and_huge_messages_change_nothing() {
    let world = World::new().await;
    let client = world.serve().await;
    for wrong in ["", "[]", "{", "null"] {
        let response = client.request(Method::POST, "/mcp").body(wrong).send().await.unwrap();
        assert_eq!(response.status(), 400, "{wrong}");
    }
    let huge = client.request(Method::POST, "/mcp").body(vec![b'x'; 2 * 1024 * 1024]).send().await;
    assert!(huge.is_err() || huge.unwrap().status() == 413);
    let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {
        "_meta": { "io.modelcontextprotocol/protocolVersion": "2026-07-28" },
    }});
    let response = client.request(Method::POST, "/mcp").json(&message).send().await.unwrap();
    assert_eq!(response.status(), 400, "the headers are missing");
    let long = "x".repeat(100_001);
    assert_eq!(refused(&client, "start_work", json!({ "text": long })).await, json!("text_too_long"));
    let sneaky = json!({ "text": "x", "access": { "files": "all" } });
    assert_eq!(refused(&client, "start_work", sneaky).await, json!("invalid_arguments"));
    assert_eq!(tool(&client, "get_request", json!({})).await, json!({ "requests": [] }));
}
