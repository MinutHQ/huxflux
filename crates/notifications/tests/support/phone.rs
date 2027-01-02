use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex},
};

use huxflux_kernel::{Error, NotificationId, Result};
use huxflux_notifications::{Address, Content, Failure, Prepared, Way};
use serde_json::{Value, json};
use tokio::sync::Notify;

/// Phones that write down what they are told, as `ann: Which one?` or `(taken back)`.
#[derive(Default)]
pub(crate) struct Phones {
    heard: Mutex<BTreeMap<String, Vec<String>>>,
    /// What still shows on each phone.
    shown: Mutex<BTreeMap<NotificationId, String>>,
    failures: Mutex<VecDeque<Failure>>,
    pub(crate) held: Mutex<Option<Arc<Notify>>>,
    pub(crate) arrived: Notify,
}

impl Phones {
    /// Since the last call.
    pub(crate) fn heard(&self, name: &str) -> Vec<String> {
        self.heard.lock().unwrap().remove(name).unwrap_or_default()
    }

    pub(crate) fn shown(&self) -> Vec<String> {
        self.shown.lock().unwrap().values().cloned().collect()
    }

    /// What happens to the next messages. They arrive all the same, as when only the reply is lost.
    pub(crate) fn fail(&self, failures: impl IntoIterator<Item = Failure>) {
        self.failures.lock().unwrap().extend(failures);
    }
}

pub(crate) struct ByPhone(pub(crate) Arc<Phones>);

#[async_trait::async_trait]
impl Way for ByPhone {
    fn name(&self) -> &'static str {
        "phone"
    }

    fn is_for_apps(&self) -> bool {
        true
    }

    fn accept(&self, address: Value) -> Result<Address> {
        let number = address["number"].as_str().ok_or_else(|| Error::invalid("invalid_address", "no"))?;
        Ok(Address { saved: json!({ "number": number }), secret: None })
    }

    fn prepared(&self, address: &Value, _id: NotificationId, content: &Content) -> Result<Option<Prepared>> {
        let Content::Show { title, .. } = content else { return Ok(None) };
        let url = address["number"].as_str().unwrap().to_owned();
        let (authorization, topic, key) = Default::default();
        Ok(Some(Prepared { url, authorization, topic, key, body: title.clone() }))
    }

    async fn send(&self, address: &Value, id: NotificationId, content: &Content) -> Result<(), Failure> {
        let phones = &self.0;
        let text = match content {
            Content::Show { title, text, .. } => {
                let text = format!("{title}: {text}");
                phones.shown.lock().unwrap().insert(id, text.clone());
                text
            }
            Content::TakeBack { .. } => {
                phones.shown.lock().unwrap().remove(&id);
                "(taken back)".into()
            }
        };
        let number = address["number"].as_str().unwrap().to_owned();
        phones.heard.lock().unwrap().entry(number).or_default().push(text);
        phones.arrived.notify_one();
        let held = phones.held.lock().unwrap().take();
        if let Some(held) = held {
            held.notified().await;
        }
        phones.failures.lock().unwrap().pop_front().map_or(Ok(()), Err)
    }
}
