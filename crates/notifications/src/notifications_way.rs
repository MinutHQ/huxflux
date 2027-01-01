//! The standard that every way to send follows.

use std::sync::Arc;

use huxflux_kernel::{Error, NotificationId, Result};
use serde::Serialize;
use serde_json::Value;
use tokio::sync::watch::Receiver;
use utoipa::ToSchema;

use crate::notifications_notice::Content;

/// A way to reach a device, such as Web Push.
#[async_trait::async_trait]
pub trait Way: Send + Sync + 'static {
    fn name(&self) -> &str;

    /// What an app needs before it can give its address, such as a public key.
    fn public_key(&self) -> Option<String> {
        None
    }

    /// Whether an app adds only itself this way. It then ends with the app's access.
    fn is_for_apps(&self) -> bool;

    /// Checks the address that a device gives.
    fn accept(&self, address: Value) -> Result<Address>;

    /// The same as `send`, for somebody else to send it later. It has to work for 12 hours. `None` if this way needs
    /// something that nobody else may have.
    fn prepared(
        &self,
        _address: &Value,
        _id: NotificationId,
        _content: &Content,
    ) -> Result<Option<Prepared>> {
        Ok(None)
    }

    /// Must end by itself within a few seconds. A repeated message has the same ID.
    async fn send(&self, address: &Value, id: NotificationId, content: &Content) -> Result<(), Failure>;
}

/// A request to a push service, encrypted for the device and signed by the hub.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Prepared {
    pub url: String,
    pub authorization: String,
    pub topic: String,
    /// The same for each try.
    pub key: String,
    /// In Base64.
    pub body: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Address {
    /// Saved, and given to `send`.
    pub saved: Value,
    /// Shown to the user this once.
    pub secret: Option<String>,
}

/// Why something was not sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The device doesn't exist any more, so it is forgotten.
    Gone,
    /// Trying again can work, at the earliest after this time.
    Later { message: String, after_ms: Option<i64> },
    /// The service left it out on purpose, and says so. That is no problem, and nothing is tried again.
    Skipped { message: String },
    /// Trying again doesn't help.
    Refused { message: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = NotificationWay)]
pub struct WayInfo {
    pub name: String,
    pub public_key: Option<String>,
}

/// All ways of this hub.
#[derive(Clone, Default)]
pub struct Ways {
    own: Arc<Vec<Arc<dyn Way>>>,
    added: Option<Receiver<Vec<Arc<dyn Way>>>>,
}

impl Ways {
    pub fn new(ways: Vec<Box<dyn Way>>) -> Self {
        Self { own: Arc::new(ways.into_iter().map(Arc::from).collect()), added: None }
    }

    /// More of them, which can change at any time.
    #[must_use]
    pub fn with_added(self, added: Receiver<Vec<Arc<dyn Way>>>) -> Self {
        Self { added: Some(added), ..self }
    }

    fn all(&self) -> Vec<Arc<dyn Way>> {
        let added = self.added.as_ref().map(|added| added.borrow().clone()).unwrap_or_default();
        self.own.iter().cloned().chain(added).collect()
    }

    pub(crate) fn find(&self, name: &str) -> Result<Arc<dyn Way>> {
        let unknown = || Error::invalid("unknown_way", "This hub can't send notifications that way.");
        self.all().into_iter().find(|way| way.name() == name).ok_or_else(unknown)
    }

    pub(crate) fn describe(&self) -> Vec<WayInfo> {
        let info = |way: Arc<dyn Way>| WayInfo { name: way.name().into(), public_key: way.public_key() };
        self.all().into_iter().map(info).collect()
    }
}
