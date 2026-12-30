//! An issue on its way through the whole hub, with a tracker on the same computer.

use std::time::Duration;

use huxflux_trackerkit::{Asked, FakeService};
use reqwest::Method;
use serde_json::{Value, json};

use crate::support::{SOON, hub};

/// `me@example.com:wrong`
fn wrong_key() -> &'static str {
    "Basic bWVAZXhhbXBsZS5jb206d3Jvbmc="
}

fn answer(asked: &Asked) -> (u16, Vec<(&'static str, String)>, Value) {
    if asked.authorization == wrong_key() {
        return (401, Vec::new(), Value::Null);
    }
    let answer = match asked.path.rsplit('/').next().unwrap() {
        "myself" => json!({ "accountId": "me", "displayName": "Me" }),
        "bulkfetch" => json!({ "issueErrors": [], "issues": [{ "id": "1", "key": "WEB-1", "fields": {
            "summary": "Fix the login",
            "status": { "name": "To do", "statusCategory": { "key": "new" } },
            "updated": "2026-01-01T00:00:00.000+0000",
        } }] }),
        _ => json!({ "comments": [] }),
    };
    (200, Vec::new(), answer)
}

#[tokio::test]
async fn an_issue_becomes_a_task_and_the_key_stays_secret() {
    let service = FakeService::start(answer).await;
    let home = hub().await;
    let new = json!({ "tracker": "jira", "address": service.address, "account": "me@example.com",
        "key": "very-secret" });
    let tracker = home.client.post("/v1/trackers", &new).await["id"].take();
    let id = home.client.post("/v1/issues", &json!({ "issue": "WEB-1" })).await["id"].take();
    let address = format!("/v1/tasks/{}", id.as_str().unwrap());
    let read = async {
        loop {
            let task = home.client.get(&address).await.1;
            if task["title"] == "Fix the login" {
                return task;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let task = tokio::time::timeout(SOON, read).await.unwrap();
    let url = service.address.join("browse/WEB-1").unwrap();
    assert_eq!((&task["issue"]["url"], &task["issue"]["state"]), (&json!(url), &json!("To do")));
    let trackers = home.client.get("/v1/trackers").await.1;
    assert_eq!(trackers["connections"][0]["id"], tracker);
    assert_eq!(trackers["trackers"].as_array().unwrap().len(), 2);
    assert!(!trackers.to_string().contains("very-secret"));
    let (status, _) = home.client.send(Method::DELETE, &format!("{address}/issue"), &Value::Null).await;
    assert!(status.is_success());
    assert_eq!(home.client.get(&address).await.1["issue"]["is_linked"], json!(false));
}

#[tokio::test]
async fn a_key_that_is_refused_waits_for_the_user() {
    let service = FakeService::start(answer).await;
    let home = hub().await;
    let mut events = home.client.follow("?topics=needs-you").await;
    let new = json!({ "tracker": "jira", "address": service.address, "account": "me@example.com",
        "key": "wrong" });
    let tracker = home.client.post("/v1/trackers", &new).await["id"].take();
    events.next().await.unwrap();
    let need = home.client.get("/v1/needs-you").await.1[0].take();
    assert_eq!(need["kind"], json!("sign_in"));
    let address = format!("/v1/trackers/{}", tracker.as_str().unwrap());
    home.client.post(&address, &json!({ "key": "very-secret" })).await;
    events.next().await.unwrap();
    assert_eq!(home.client.get("/v1/needs-you").await.1, json!([]));
}
