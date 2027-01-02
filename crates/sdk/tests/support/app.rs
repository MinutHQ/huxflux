use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use huxflux_sdk::{Following, Hub, Keys, Problem, Result, Sdk, Timing, Update};
use serde_json::Value;
use tokio::time::timeout;

/// In place of a keychain.
#[derive(Default)]
pub(crate) struct Memory(Mutex<Option<Vec<u8>>>);

impl Keys for Memory {
    fn read(&self) -> Result<Option<Vec<u8>>> {
        Ok(self.0.lock().map_err(|_| Problem::new("locked", ""))?.clone())
    }

    fn save(&self, secret: Vec<u8>) -> Result<()> {
        *self.0.lock().map_err(|_| Problem::new("locked", ""))? = Some(secret);
        Ok(())
    }
}

pub(crate) fn keys() -> Arc<Memory> {
    Arc::default()
}

pub(crate) fn quick() -> Timing {
    Timing {
        silence: Duration::from_millis(400),
        answer: Duration::from_millis(1500),
        long_answer: Duration::from_millis(1500),
        home: Duration::from_millis(500),
        first_wait: Duration::from_millis(5),
        longest_wait: Duration::from_millis(40),
        together: Duration::from_millis(10),
        between_updates: Duration::from_millis(5),
        save: Duration::from_millis(20),
        ..Timing::default()
    }
}

/// An app that is paired with the hub at this address.
pub(crate) async fn app(folder: &Path, keys: &Arc<Memory>, hub: &str) -> (Sdk, Hub) {
    let sdk = Sdk::open_with(folder.into(), "phone".into(), Arc::clone(keys) as _, quick()).await.unwrap();
    let hub = sdk.add_with_token(hub.into(), "secret".into()).await.unwrap();
    (sdk, hub)
}

/// What a screen has after each update.
#[derive(Debug, Default)]
pub(crate) struct Shown {
    pub(crate) items: Vec<Value>,
    /// If it isn't a list.
    pub(crate) whole: Value,
    pub(crate) is_fresh: bool,
    pub(crate) seq: u64,
    pub(crate) problems: Vec<String>,
    pub(crate) updates: usize,
}

fn id(item: &Value) -> &str {
    item["id"].as_str().unwrap()
}

impl Shown {
    pub(crate) fn apply(&mut self, update: Update) {
        self.updates += 1;
        let read = |text: &String| serde_json::from_str::<Value>(text).unwrap();
        match update {
            Update::Whole { json, is_fresh, seq } => {
                self.whole = read(&json);
                self.items = self.whole.as_array().cloned().unwrap_or_default();
                (self.is_fresh, self.seq) = (is_fresh, seq);
            }
            Update::Changed { ids, items, texts, is_fresh, seq } => {
                let changed: Vec<Value> = items.iter().map(read).collect();
                for item in &mut self.items {
                    if let Some(new) = changed.iter().find(|new| id(new) == id(item)) {
                        *item = new.clone();
                    }
                }
                if let Some(ids) = ids {
                    let all = self.items.iter().chain(&changed);
                    let all: Vec<_> = all.cloned().collect();
                    let find = |wanted: &String| all.iter().find(|item| id(item) == wanted).unwrap().clone();
                    self.items = ids.iter().map(find).collect();
                }
                for more in texts {
                    let item = self.items.iter_mut().find(|item| id(item) == more.id).unwrap();
                    let text = item["content"]["text"].as_str().unwrap().to_owned() + &more.text;
                    item["content"]["text"] = text.into();
                }
                (self.is_fresh, self.seq) = (is_fresh, seq);
            }
            Update::Refused(problem) => self.problems.push(problem.code),
        }
    }

    /// Applies updates until it looks as it should.
    pub(crate) async fn until(&mut self, following: &Following, done: impl Fn(&Self) -> bool) {
        let wait = async {
            while !done(self) {
                let update = following.next().await.unwrap();
                self.apply(update);
            }
        };
        let in_time = timeout(Duration::from_secs(8), wait).await.is_ok();
        assert!(in_time, "it stays as {} items, {self:?}", self.items.len());
    }
}

pub(crate) async fn until(what: &str, done: impl Fn() -> bool) {
    for _ in 0..1600 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("it never happens that {what}");
}
