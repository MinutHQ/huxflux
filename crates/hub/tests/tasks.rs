use crate::support::hub;
use reqwest::Method;
use serde_json::{Value, json};

#[tokio::test]
async fn the_board_works_over_http() {
    let home = hub().await;
    let client = &home.client;
    let mut events = client.follow("").await;
    let gates = json!([{ "kind": "command", "name": "tests", "command": "make test" }, { "kind": "review" }]);
    let first = client.post("/v1/tasks", &json!({ "title": "one", "gates": gates })).await["id"].clone();
    let created = events.next().await.unwrap();
    assert_eq!((created.kind.as_str(), &created.data["data"]["state"]), ("task.created", &json!("ready")));
    let second =
        client.post("/v1/tasks", &json!({ "title": "two", "depends_on": [first] })).await["id"].clone();
    let path = |id: &Value, rest: &str| format!("/v1/tasks/{}{rest}", id.as_str().unwrap());
    let (_, board) = client.get("/v1/tasks").await;
    assert_eq!((&board[0]["number"], &board[1]["state"]), (&json!(1), &json!("planned")));
    assert_eq!((&board[1]["waits_for"], &board[0]["gates"][0]["seconds"]), (&json!([first]), &json!(600)));

    client.post(&path(&second, "/order"), &json!({ "before": first })).await;
    assert_eq!(client.get("/v1/tasks").await.1[0]["id"], second);
    client.post(&path(&first, ""), &json!({ "title": "One" })).await;
    client.post(&path(&first, "/comments"), &json!({ "text": "Careful" })).await;
    let (_, details) = client.get(&path(&first, "")).await;
    assert_eq!((&details["title"], &details["comments"][0]["text"]), (&json!("One"), &json!("Careful")));
    let change = details["changes"][1]["id"].as_str().unwrap();
    client.post(&format!("/v1/task-changes/{change}/undo"), &Value::Null).await;
    assert_eq!(client.get(&path(&first, "")).await.1["title"], "one");

    let (machine, _) = client.pair_machine("laptop").await;
    let to = json!({ "to": "new", "harness": "claude", "machine": machine });
    let agent = client.post(&path(&first, "/assign"), &to).await["id"].clone();
    let state = |to: Value| (path(&first, "/state"), to);
    let (at, blocked) = state(json!({ "to": "blocked", "reason": "Which color?" }));
    client.post(&at, &blocked).await;
    let (_, mine) = client.get("/v1/tasks?needs_attention=true").await;
    assert_eq!((mine.as_array().unwrap().len(), &mine[0]["worker"]["agent"]), (1, &agent));
    client.post(&at, &json!({ "to": "working", "text": "Blue" })).await;
    let early = client.refused(Method::POST, &at, &json!({ "to": "checking" })).await;
    assert_eq!(early, (409, "workspace_not_ready".into()));
    let review = json!({ "approve": true });
    let early = client.refused(Method::POST, &path(&first, "/review"), &review).await;
    assert_eq!(early, (409, "nothing_to_review".into()));

    client.post(&at, &json!({ "to": "done" })).await;
    assert_eq!(client.get(&path(&second, "")).await.1["state"], "ready");
    client.post(&path(&second, "/state"), &json!({ "to": "closed" })).await;
    assert_eq!(client.get("/v1/tasks").await.1, json!([]));
    let (_, old) = client.get("/v1/tasks/finished?limit=1").await;
    assert_eq!((old.as_array().unwrap().len(), &old[0]["id"]), (1, &second));
    let (_, older) = client.get("/v1/tasks/finished?before=2").await;
    assert_eq!((older.as_array().unwrap().len(), &older[0]["id"]), (1, &first));
    client.post(&path(&second, "/state"), &json!({ "to": "open" })).await;
    let other = "prj_00000000000000000000000000000001";
    assert_eq!(client.get(&format!("/v1/tasks?project={other}")).await.1, json!([]));
    assert_eq!(client.get("/v1/tasks").await.1[0]["id"], second);
}

#[tokio::test]
async fn a_task_finds_its_repository_and_no_answer_has_the_key_of_the_decider() {
    let home = hub().await;
    let repository = async |name: &str| {
        let url = format!("https://example.com/acme/{name}.git");
        home.client.post("/v1/repositories", &json!({ "name": name, "url": url })).await["id"].take()
    };
    let (web, _) = (repository("web").await, repository("api").await);
    let new = json!({ "title": "Look at https://example.com/acme/web/issues/1", "choose_repository": true });
    let id = home.client.post("/v1/tasks", &new).await["id"].take();
    let address = format!("/v1/tasks/{}", id.as_str().unwrap());
    let found = async {
        loop {
            let task = home.client.get(&address).await.1;
            if task["repository_choice"]["state"] != "waiting" {
                return task;
            }
            tokio::task::yield_now().await;
        }
    };
    let task = tokio::time::timeout(crate::support::SOON, found).await.unwrap();
    assert_eq!((&task["repository"], &task["repository_choice"]["state"]), (&web, &json!("known")));
    let choice = home.client.post("/v1/repository-choices", &json!({ "text": "Is web slow?" })).await;
    assert_eq!((&choice["repository"], &choice["choice"]["state"]), (&web, &json!("likely")));

    // Nothing is sent to it, because it is only connected.
    home.client.post("/v1/decider", &json!({ "decider": "jev", "key": "very-secret" })).await;
    let decider = home.client.get("/v1/decider").await.1;
    assert_eq!(decider["connection"]["has_key"], json!(true));
    assert!(!decider.to_string().contains("very-secret"));
}
