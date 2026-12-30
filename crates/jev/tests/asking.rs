use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
    routing::post,
};
use huxflux_decisions::{Access, Answer, Choice, Decider, Question};
use huxflux_jev::Jev;
use huxflux_kernel::ApiKey;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use url::Url;

type Heard = Arc<Mutex<Vec<(Option<String>, Value)>>>;

/// Always gives the same reply, and remembers what it was asked.
async fn server(path: &str, reply: impl Fn() -> Response + Clone + Send + Sync + 'static) -> (Url, Heard) {
    let heard = Heard::default();
    let log = Arc::clone(&heard);
    let handler = async move |headers: HeaderMap, Json(body): Json<Value>| {
        let key = headers.get("authorization").map(|key| key.to_str().unwrap().to_owned());
        log.lock().unwrap().push((key, body));
        reply()
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
    let app = Router::new().route(path, post(handler));
    tokio::spawn(async move { axum::serve(listener, app).await });
    (address, heard)
}

fn question() -> Question {
    let option =
        |name: &str, about: Option<&str>| Choice { name: name.into(), description: about.map(Into::into) };
    Question {
        text: "Fix the login page".into(),
        question: "Which repository?".into(),
        options: vec![option("web", Some("acme/web")), option("api", None)],
    }
}

fn access(address: Option<Url>, key: Option<&str>, model: Option<&str>) -> Access {
    let key = key.map(|key| ApiKey::try_from(key.to_owned()).unwrap());
    Access { address, key, model: model.map(Into::into) }
}

fn good() -> Response {
    let answer = json!({
        "type": "choice", "choice": "web", "confidence": 0.9, "probabilities": { "web": 0.97, "api": 0.03 },
    });
    let usage = json!({ "input_tokens": 90, "output_tokens": 1 });
    Json(json!({ "model": "jev-1.14.0", "answers": { "decision": answer }, "usage": usage })).into_response()
}

fn expected() -> Answer {
    Answer::from([("web".into(), 0.97), ("api".into(), 0.03)])
}

#[tokio::test]
async fn the_hosted_one_gets_the_key_and_a_model() {
    let (address, heard) = server("/v1/systemone", good).await;
    let jev = Jev::hosted_at(address).unwrap();
    let answer = jev.decide(&access(None, Some("secret"), None), &question()).await;
    assert_eq!(answer, Ok(expected()));
    let asked = json!({
        "type": "choice", "instructions": "Which repository?", "criteria": { "web": "acme/web", "api": null },
    });
    let body = json!({
        "model": "jev-latest", "state": "Fix the login page", "questions": { "decision": asked },
    });
    assert_eq!(*heard.lock().unwrap(), [(Some("Bearer secret".into()), body)]);
}

#[tokio::test]
async fn the_users_own_one_needs_no_key_and_can_be_in_a_folder() {
    let (address, heard) = server("/kev/v1/systemone", good).await;
    let kev = Jev::own().unwrap();
    for address in [address.join("kev").unwrap(), address.join("kev/").unwrap()] {
        assert_eq!(
            kev.decide(&access(Some(address), None, Some("kev-4b")), &question()).await,
            Ok(expected())
        );
    }
    let heard = heard.lock().unwrap();
    assert!(heard.iter().all(|(key, body)| key.is_none() && body["model"] == "kev-4b"));
}

#[tokio::test]
async fn whatever_goes_wrong_is_said_without_the_key() {
    type Reply = fn() -> Response;
    let cases: [(Reply, &str); 7] = [
        (|| StatusCode::UNAUTHORIZED.into_response(), "It refused the key."),
        (|| (StatusCode::TOO_MANY_REQUESTS, "secret").into_response(), "Its limit is reached for now."),
        (|| (StatusCode::BAD_REQUEST, "secret").into_response(), "It answered 400 Bad Request."),
        (|| Redirect::temporary("/elsewhere").into_response(), "It answered 307 Temporary Redirect."),
        (|| "<html>".into_response(), "It answered in another form than expected."),
        (|| Json(json!({ "answers": {} })).into_response(), "It didn't answer the question."),
        (
            || Json(json!({ "answers": { "decision": { "probabilities": [1] } } })).into_response(),
            "It answered in another form than expected.",
        ),
    ];
    for (reply, expected) in cases {
        let (address, heard) = server("/v1/systemone", reply).await;
        let jev = Jev::hosted_at(address).unwrap();
        let answer = jev.decide(&access(None, Some("secret"), None), &question()).await;
        assert_eq!(answer, Err(expected.into()));
        assert_eq!(heard.lock().unwrap().len(), 1, "it is asked only once");
    }
}

#[tokio::test]
async fn one_that_is_off_is_noticed() {
    let kev = Jev::own().unwrap();
    let address = "http://me:secret@127.0.0.1:9".parse().ok();
    let (access, question) = (access(address, None, None), question());
    let asking = kev.decide(&access, &question);
    let error = tokio::time::timeout(Duration::from_secs(5), asking).await.unwrap().unwrap_err();
    assert!(error.starts_with("It can't be reached") && !error.contains("secret"), "{error}");
}
