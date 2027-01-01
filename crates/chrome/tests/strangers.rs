//! Programs on this computer that are not the user's Chrome.

use std::{fs, time::Duration};

use aws_lc_rs::hmac::{HMAC_SHA256, Key, sign};
use huxflux_protocol::ChromeState;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    net::{
        UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf},
    },
};

use crate::support::{User, Worker};

struct Stranger {
    nonce: String,
    lines: Lines<BufReader<OwnedReadHalf>>,
    output: OwnedWriteHalf,
}

impl Stranger {
    async fn of(user: &User) -> Self {
        let (input, output) =
            UnixStream::connect(user.place.folder.join("socket")).await.unwrap().into_split();
        let mut lines = BufReader::new(input).lines();
        let hello: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        Self { nonce: hello["nonce"].as_str().unwrap().into(), lines, output }
    }

    async fn answers(&mut self, message: Value) -> Value {
        self.output.write_all(format!("{message}\n").as_bytes()).await.unwrap();
        serde_json::from_str(&self.lines.next_line().await.unwrap().unwrap()).unwrap()
    }

    /// As the extension does it, with this secret.
    async fn greets(&mut self, secret: &str, pairs: bool) -> Value {
        let proof = proof(secret, &["extension", &self.nonce, "2"]);
        self.answers(json!({ "type": "hello", "nonce": "2", "proof": proof, "pairs": pairs })).await
    }
}

fn proof(secret: &str, words: &[&str]) -> String {
    let proof = sign(&Key::new(HMAC_SHA256, secret.as_bytes()), words.join("\n").as_bytes());
    proof.as_ref().iter().fold(String::new(), |text, byte| text + &format!("{byte:02x}"))
}

async fn code(user: &User) -> String {
    user.chrome.connect().await.unwrap().code.replace('-', "")
}

#[tokio::test]
async fn nobody_gets_in_without_the_code_and_it_works_once() {
    let user = User::new().await;
    let code = code(&user).await;
    for (secret, pairs) in [("", true), ("WRONG", true), ("", false), (code.as_str(), false)] {
        assert_eq!(Stranger::of(&user).await.greets(secret, pairs).await["type"], "refused", "{secret}");
    }
    let mut chrome = Stranger::of(&user).await;
    let answer = chrome.greets(&code, true).await;
    assert_eq!(answer["proof"], proof(&code, &["runner", "2", &chrome.nonce]));
    let key = answer["key"].as_str().unwrap();
    assert!(key.len() == 64 && !answer.to_string().contains(&code));
    user.until(ChromeState::Connected).await;

    assert_eq!(Stranger::of(&user).await.greets(&code, true).await["type"], "refused", "used already");
    let mut again = Stranger::of(&user).await;
    let answer = again.greets(key, false).await;
    assert_eq!((&answer["type"], answer.get("key")), (&json!("proof"), None));
    assert_eq!(chrome.lines.next_line().await.unwrap(), None, "the newest one replaces the one before");
}

#[tokio::test]
async fn guessing_ends_the_code_and_so_does_time() {
    let user = User::new().await;
    let first = code(&user).await;
    for _ in 0..5 {
        assert_eq!(Stranger::of(&user).await.greets("GUESS", true).await["type"], "refused");
    }
    assert_eq!(Stranger::of(&user).await.greets(&first, true).await["type"], "refused");

    let second = code(&user).await;
    user.clock.advance(Duration::from_secs(601));
    assert_eq!(Stranger::of(&user).await.greets(&second, true).await["type"], "refused");
}

#[tokio::test]
async fn one_connection_gets_one_try_and_no_answer_fits_another() {
    let user = User::new().await;
    let code = code(&user).await;
    let (mut one, mut other) = (Stranger::of(&user).await, Stranger::of(&user).await);
    let overheard = proof(&code, &["extension", &one.nonce, "2"]);
    let hello = json!({ "type": "hello", "nonce": "2", "proof": overheard, "pairs": true });
    assert_eq!(other.answers(hello.clone()).await["type"], "refused");
    one.nonce.clear();
    assert_eq!(one.greets("WRONG", true).await["type"], "refused");
    one.output.write_all(format!("{hello}\n").as_bytes()).await.unwrap();
    let more = tokio::time::timeout(Duration::from_millis(200), one.lines.next_line()).await;
    assert!(more.is_err(), "{more:?}");
}

#[tokio::test]
async fn a_key_that_was_taken_back_is_worth_nothing() {
    let user = User::new().await;
    let code = code(&user).await;
    let mut changes = user.chrome.changes();
    let mut chrome = Stranger::of(&user).await;
    assert!(!changes.has_changed().unwrap(), "nobody has proven anything yet");
    let answer = chrome.greets(&code, true).await;
    changes.changed().await.unwrap();
    assert_eq!(user.chrome.state().await.unwrap(), ChromeState::Connected);
    user.chrome.forget().await.unwrap();
    changes.changed().await.unwrap();
    assert_eq!(user.chrome.state().await.unwrap(), ChromeState::NotSetUp);
    assert!(!fs::exists(user.place.folder.join("key")).unwrap());
    let key = answer["key"].as_str().unwrap();
    assert_eq!(Stranger::of(&user).await.greets(key, false).await["type"], "refused");
}

#[tokio::test]
async fn a_command_without_chrome_fails_at_once() {
    let user = User::new().await;
    let worker = Worker::new(&user.chrome, &["https://a.dev".into()]);
    assert!(worker.says(&["open", "a.dev"]).await.contains("isn't open"));
}
