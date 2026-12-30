//! The standard that every way to send follows.

use std::sync::Arc;

use huxflux_kernel::{Error, NotificationId, Result};
use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;

use crate::notifications_notice::Content;

/// A way to reach a device, such as Web Push.
#[async_trait::async_trait]
pub trait Way: Send + Sync + 'static {
    fn name(&self) -> &'static str;

    /// What an app needs before it can give its address, such as a public key.
    fn public_key(&self) -> Option<String> {
        None
    }

    /// Whether an app adds only itself this way. It then ends with the app's access.
    fn is_for_apps(&self) -> bool;

    /// Checks the address that a device gives.
    fn accept(&self, address: Value) -> Result<Address>;

    /// Must end by itself within a few seconds. A repeated message has the same ID.
    async fn send(&self, address: &Value, id: NotificationId, content: &Content) -> Result<(), Failure>;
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

#[derive(Clone, Default)]
pub struct Ways(Arc<Vec<Box<dyn Way>>>);

impl Ways {
    pub fn new(ways: Vec<Box<dyn Way>>) -> Self {
        Self(Arc::new(ways))
    }

    pub(crate) fn find(&self, name: &str) -> Result<&dyn Way> {
        let unknown = || Error::invalid("unknown_way", "This hub can't send notifications that way.");
        self.0.iter().find(|way| way.name() == name).map(Box::as_ref).ok_or_else(unknown)
    }

    pub(crate) fn describe(&self) -> Vec<WayInfo> {
        let info = |way: &dyn Way| WayInfo { name: way.name().into(), public_key: way.public_key() };
        self.0.iter().map(|way| info(way.as_ref())).collect()
    }
}
