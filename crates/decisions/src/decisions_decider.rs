//! The standard that every decider follows. It only answers. What counts as sure is decided here, not there.

use std::{collections::BTreeMap, sync::Arc};

use huxflux_kernel::{ApiKey, Error, Result};
use serde::Serialize;
use url::Url;
use utoipa::ToSchema;

use crate::decisions_model::Question;

/// The probability of each option, by its name.
pub type Answer = BTreeMap<String, f64>;

/// A service or program that chooses between options.
#[async_trait::async_trait]
pub trait Decider: Send + Sync + 'static {
    fn describe(&self) -> DeciderInfo;

    /// Sends one request. An error is for the user, and may not contain the key.
    async fn decide(&self, access: &Access, question: &Question) -> Result<Answer, String>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct DeciderInfo {
    pub id: &'static str,
    pub name: &'static str,
    /// The user runs it, so the hub has to know where.
    pub needs_address: bool,
    pub needs_key: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Access {
    pub address: Option<Url>,
    pub key: Option<ApiKey>,
    /// Without one, the decider's own default.
    pub model: Option<String>,
}

#[derive(Clone, Default)]
pub struct Deciders(Arc<Vec<Box<dyn Decider>>>);

impl Deciders {
    pub fn new(deciders: Vec<Box<dyn Decider>>) -> Self {
        Self(Arc::new(deciders))
    }

    pub(crate) fn find(&self, id: &str) -> Result<&dyn Decider> {
        let unknown = || Error::invalid("unknown_decider", "This hub doesn't know this decider.");
        self.0.iter().find(|decider| decider.describe().id == id).map(Box::as_ref).ok_or_else(unknown)
    }

    pub(crate) fn describe(&self) -> Vec<DeciderInfo> {
        self.0.iter().map(|decider| decider.describe()).collect()
    }
}
