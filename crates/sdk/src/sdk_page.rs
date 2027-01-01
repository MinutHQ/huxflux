//! What the page of an artifact asks the app that shows it.

use std::sync::Arc;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use hyper::Method;
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::{
    sdk_hub::Hub,
    sdk_problem::{Problem, Result},
    sdk_ways::Ask,
};

/// More than a page can say that wants to save the largest record.
const LARGEST: usize = 1024 * 1024;

/// Answers one open page. Nothing is saved before `decide(true)`, whatever the page says.
pub struct PageData {
    hub: Hub,
    path: String,
    /// `None` until the user has decided.
    agreed: watch::Sender<Option<bool>>,
    asks: watch::Sender<bool>,
}

impl Hub {
    /// For a page from `/v1/artifacts/{id}/page` that has `data`. `agreed` is whether the user has said yes for this
    /// artifact before. The app remembers that.
    pub fn page_data(&self, artifact: &str, agreed: bool) -> PageData {
        PageData {
            hub: self.clone(),
            path: format!("/v1/artifacts/{artifact}/data"),
            agreed: watch::Sender::new(agreed.then_some(true)),
            asks: watch::Sender::new(false),
        }
    }
}

fn refusal(code: &str, message: &str) -> String {
    json!({ "error": { "code": code, "message": message } }).to_string()
}

impl PageData {
    /// `asked` is what comes behind the address `ask`. The answer is for the page, also if something went wrong.
    pub async fn answer(&self, asked: &str) -> String {
        let read = (asked.len() <= LARGEST).then(|| URL_SAFE_NO_PAD.decode(asked).ok()).flatten();
        let asked: Option<Value> = read.and_then(|asked| serde_json::from_slice(&asked).ok());
        let Some(asked) = asked else { return refusal("invalid", "This isn't a question of a page.") };
        let agreed = *self.agreed.borrow();
        match asked.get("do").and_then(Value::as_str) {
            Some("ask") => {
                self.asks.send_replace(true);
                json!({ "result": agreed }).to_string()
            }
            Some("start" | "list" | "changes") => self.pass_on(asked).await,
            Some("add" | "change" | "remove") if agreed == Some(true) => self.pass_on(asked).await,
            Some("add" | "change" | "remove") => {
                refusal("declined", "The person doesn't want this page to save something.")
            }
            _ => refusal("invalid", "There is no such question."),
        }
    }

    /// As it was read here, so that the hub can't read something else in it.
    async fn pass_on(&self, asked: Value) -> String {
        let (ways, path) = (Arc::clone(&self.hub.core.ways), self.path.clone());
        let ask = async move { Ok(ways.ask(Ask::json(Method::POST, path, &asked)).await?) };
        match self.hub.sdk.work.run(ask).await {
            Ok(answer) => String::from_utf8_lossy(&answer).into_owned(),
            Err(Problem { message, .. }) => refusal("unavailable", &message),
        }
    }

    /// Waits until the page wants to save something for the first time. Ask the user then.
    pub async fn wants_to_save(&self) -> Result<()> {
        let mut asks = self.asks.subscribe();
        let wants = async move { asks.wait_for(|asks| *asks).await.map(drop) };
        wants.await.map_err(|_| Problem::new("closed", "The page was closed."))
    }

    /// What the user said. A no counts until the page is opened again.
    pub fn decide(&self, agrees: bool) {
        self.agreed.send_if_modified(|agreed| {
            let is_new = agreed.is_none();
            if is_new {
                *agreed = Some(agrees);
            }
            is_new
        });
    }
}
