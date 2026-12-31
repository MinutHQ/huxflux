use reqwest::Method;
use serde_json::{Value, json};

use crate::support::{created, home, ok, refused};

#[tokio::test]
async fn it_takes_the_comments_that_the_protocol_allows() {
    let home = home().await;
    let made = home.push("1", Value::Null).await;
    let path = format!("/artifacts/{}/comments", made["id"].as_str().unwrap());
    let send = |key: String, mut comment: Value| {
        comment["version"] = made["current"].clone();
        home.ask(Method::POST, &path).header("idempotency-key", key).json(&comment)
    };
    let examples: Value =
        serde_json::from_str(include_str!("../../commonartifacts/examples/comments.json")).unwrap();
    let (right, wrong) = (examples["right"].as_array().unwrap(), examples["wrong"].as_array().unwrap());
    for (number, comment) in right.iter().enumerate() {
        let saved = created(send(format!("right {number}"), comment.clone())).await;
        assert_eq!((&saved["text"], &saved["place"]["type"]), (&comment["text"], &comment["place"]["type"]));
    }
    for (number, comment) in wrong.iter().enumerate() {
        let answer = refused(send(format!("wrong {number}"), comment.clone())).await;
        assert_eq!(answer, (400, "invalid".into()), "{comment}");
    }
    assert_eq!(home.get(&path).await["items"].as_array().unwrap().len(), right.len());
}

#[tokio::test]
async fn a_key_is_for_one_comment_also_after_it_was_changed() {
    let home = home().await;
    let made = home.push("1", Value::Null).await;
    let path = format!("/artifacts/{}/comments", made["id"].as_str().unwrap());
    let send = |text: &str| {
        let comment = json!({ "version": made["current"], "text": text });
        home.ask(Method::POST, &path).header("idempotency-key", "a").json(&comment)
    };
    let first = created(send("One")).await;
    let change = home.ask(Method::PATCH, &format!("{path}/{}", first["id"].as_str().unwrap()));
    ok(change.json(&json!({ "text": "Better" }))).await;
    let again = send("One").send().await.unwrap();
    assert_eq!(again.status().as_u16(), 200);
    assert_eq!(again.json::<Value>().await.unwrap()["id"], first["id"]);
    assert_eq!(refused(send("Better")).await, (400, "invalid".into()));
}

#[tokio::test]
async fn people_and_agents_talk_about_it() {
    let home = home().await;
    let made = home.push("1", Value::Null).await;
    let path = format!("/artifacts/{}/comments", made["id"].as_str().unwrap());
    let content =
        json!({ "version": made["current"], "text": "Good", "place": { "type": "quote", "text": "1" } });
    let send = || home.agent(Method::POST, &path).header("idempotency-key", "a").json(&content);
    let first = ok(send()).await;
    assert_eq!(ok(send()).await["id"], first["id"]);
    assert_eq!(first["by"]["agent"]["system"], "Laptop");
    assert!(first["by"]["person"]["name"].is_string());
    let one = format!("{path}/{}", first["id"].as_str().unwrap());
    let changed = ok(home.ask(Method::PATCH, &one).json(&json!({ "resolved": true }))).await;
    assert_eq!((&changed["resolved"], &changed["place"]["text"]), (&json!(true), &json!("1")));
    let wrong = json!({ "version": "a".repeat(64), "text": "a" });
    let wrong = home.ask(Method::POST, &path).header("idempotency-key", "b").json(&wrong);
    assert_eq!(refused(wrong).await, (404, "not_found".into()));
    ok(home.ask(Method::DELETE, &one)).await;
    assert_eq!(home.get(&path).await["items"], json!([]));
}
