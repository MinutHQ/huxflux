#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

use std::time::Duration;

use axum::{
    Router,
    body::{Body as Content, to_bytes},
    extract::State,
    http::{Request, StatusCode},
    routing::post,
};
use huxflux_kernel::{Error, Supervisor};
use huxflux_store::{Migration, Store};
use huxflux_web::{Body, Created, Failed, MIGRATIONS, Private, Reply, Sender, Web, forget_replies};
use tempfile::TempDir;
use tower::ServiceExt;

const DONE: Migration =
    Migration { feature: "test", version: 1, sql: "CREATE TABLE test_done (id INTEGER PRIMARY KEY) STRICT;" };

struct Hub {
    web: Web,
    _directory: TempDir,
}

fn hub() -> Hub {
    let directory = TempDir::new().unwrap();
    let (store, service) =
        Store::open(&directory.path().join("hub.db"), &[MIGRATIONS, &[DONE]].concat()).unwrap();
    tokio::spawn(Supervisor::new(Duration::from_secs(5)).with(service).run(std::future::pending()));
    Hub { web: Web::new(store), _directory: directory }
}

async fn create(State(web): State<Web>, Body(works, command): Body<bool>) -> Result<Reply, Failed> {
    web.run(command, move |tx| {
        tx.connection().execute("INSERT INTO test_done DEFAULT VALUES", [])?;
        let id = tx.connection().last_insert_rowid();
        if works { Ok(Created { id }) } else { Err(Error::conflict("does_not_work", "")) }
    })
    .await
}

impl Hub {
    async fn post(&self, sender: &str, key: Option<&str>, content: &str) -> (StatusCode, String) {
        self.post_at("/", sender, key, content).await
    }

    async fn post_at(
        &self,
        at: &str,
        sender: &str,
        key: Option<&str>,
        content: &str,
    ) -> (StatusCode, String) {
        let mut request = Request::post(at).extension(Sender(sender.into()));
        if let Some(key) = key {
            request = request.header("Idempotency-Key", key);
        }
        let routes = Router::new().route("/", post(create)).with_state(self.web.clone());
        let reply = routes.oneshot(request.body(Content::from(content.to_owned())).unwrap()).await.unwrap();
        let status = reply.status();
        let bytes = to_bytes(reply.into_body(), 10_000).await.unwrap();
        (status, String::from_utf8(bytes.to_vec()).unwrap())
    }

    async fn done(&self) -> u32 {
        let count = "SELECT count(*) FROM test_done";
        self.web.store.read(|c| Ok(c.query_row(count, [], |row| row.get(0))?)).await.unwrap()
    }
}

#[tokio::test]
async fn a_repeated_command_is_carried_out_once() {
    let hub = hub();
    let first = hub.post("a", Some("k"), "true").await;
    assert_eq!(first, (StatusCode::OK, r#"{"id":1}"#.into()));
    assert_eq!(hub.post("a", Some("k"), "true").await, first);
    assert_eq!(hub.done().await, 1);

    let (status, text) = hub.post("a", Some("k"), "false").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(text.contains("key_reused"), "{text}");
    // Keys belong to who sent them, and without one each request counts.
    assert_eq!(hub.post("b", Some("k"), "true").await.1, r#"{"id":2}"#);
    assert_eq!(hub.post("a", None, "true").await.1, r#"{"id":3}"#);
    assert_eq!(hub.post("a", None, "true").await.1, r#"{"id":4}"#);
}

/// HTTP/2 always has the host in the address, and HTTP/1.1 usually hasn't.
#[tokio::test]
async fn a_command_is_the_same_one_however_it_came() {
    let hub = hub();
    let at_home = hub.post("a", Some("k"), "true").await;
    assert_eq!(at_home.0, StatusCode::OK);
    assert_eq!(hub.post_at("http://hub/", "a", Some("k"), "true").await, at_home);
    assert_eq!(hub.done().await, 1);
    let elsewhere = hub.post_at("/?other", "a", Some("k"), "true").await;
    assert_eq!(elsewhere.0, StatusCode::CONFLICT, "another address is another command");
}

#[tokio::test]
async fn a_failed_command_can_be_tried_again() {
    let hub = hub();
    for _ in 0..2 {
        let (status, text) = hub.post("a", Some("k"), "false").await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(text.contains("does_not_work"), "{text}");
    }
    assert_eq!(hub.done().await, 0);
    assert_eq!(hub.post("a", Some("k"), "true").await.0, StatusCode::OK);
}

#[tokio::test]
async fn old_replies_are_forgotten_and_new_ones_kept() {
    let hub = hub();
    hub.post("a", Some("k"), "true").await;
    let forget = |before| hub.web.store.write(move |tx| forget_replies(tx, before));
    assert_eq!(forget(1).await.unwrap(), 0);
    assert_eq!(forget(i64::MAX).await.unwrap(), 1);
}

#[tokio::test]
async fn wrong_requests_get_an_error_with_a_code() {
    let hub = hub();
    let long = "k".repeat(201);
    for (key, content, code) in [
        (Some(""), "true", "invalid_key"),
        (Some(&*long), "true", "invalid_key"),
        (None, "{", "invalid_body"),
    ] {
        let (status, text) = hub.post("a", key, content).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(text.starts_with(&format!(r#"{{"error":{{"code":"{code}","#)), "{text}");
    }
    assert_eq!(hub.done().await, 0);
}

#[tokio::test]
async fn an_error_about_something_private_does_not_repeat_it() {
    async fn save(Private(_, _): Private<bool>) {}
    let request = Request::post("/").body(Content::from(r#""pl4nted""#)).unwrap();
    let reply = Router::<()>::new().route("/", post(save)).oneshot(request).await.unwrap();
    assert_eq!(reply.status(), StatusCode::BAD_REQUEST);
    let text = String::from_utf8(to_bytes(reply.into_body(), 10_000).await.unwrap().to_vec()).unwrap();
    assert!(text.contains("invalid_body") && !text.contains("pl4nted"), "{text}");
}
