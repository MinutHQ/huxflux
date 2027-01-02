use std::{sync::Arc, time::Duration};

use huxflux_kernel::{Error, Result};
use tokio::sync::watch::Receiver;

use crate::{
    pulls_host::{CodeHost, Description},
    pulls_merged::AfterMerge,
};

/// How long a request waits for a merge that the host is still at.
const PATIENCE: Duration = Duration::from_secs(20);

/// The code hosts of this hub. Each has one sign-in.
#[derive(Clone, Default)]
pub struct CodeHosts {
    own: Vec<Arc<dyn CodeHost>>,
    added: Option<Receiver<Vec<Arc<dyn CodeHost>>>>,
    after_merge: Option<AfterMerge>,
    patience: Option<Duration>,
}

impl CodeHosts {
    pub fn new(hosts: Vec<Arc<dyn CodeHost>>) -> Self {
        Self { own: hosts, ..Self::default() }
    }

    /// More of them, which can change at any time. They can't take the place of one that is there.
    #[must_use]
    pub fn with_added(self, added: Receiver<Vec<Arc<dyn CodeHost>>>) -> Self {
        Self { added: Some(added), ..self }
    }

    /// What else happens when the user has merged everything of an agent.
    #[must_use]
    pub fn with_after_merge(self, after: AfterMerge) -> Self {
        Self { after_merge: Some(after), ..self }
    }

    #[must_use]
    pub fn with_patience(self, patience: Duration) -> Self {
        Self { patience: Some(patience), ..self }
    }

    pub(crate) fn after_merge(&self) -> Option<AfterMerge> {
        self.after_merge
    }

    pub(crate) fn patience(&self) -> Duration {
        self.patience.unwrap_or(PATIENCE)
    }

    pub(crate) fn all(&self) -> Vec<Arc<dyn CodeHost>> {
        let added = self.added.as_ref().map(|added| added.borrow().clone()).unwrap_or_default();
        let is_new =
            |host: &Arc<dyn CodeHost>| !self.own.iter().any(|own| own.describe().id == host.describe().id);
        self.own.iter().cloned().chain(added.into_iter().filter(is_new)).collect()
    }

    /// Returns once there are others. Never if that can't happen.
    pub(crate) async fn changed(&mut self) {
        if let Some(added) = &mut self.added
            && added.changed().await.is_ok()
        {
            return;
        }
        std::future::pending::<()>().await;
    }

    pub(crate) fn recognise(&self, address: &str) -> Option<(String, String)> {
        self.all().iter().find_map(|host| Some((host.describe().id, host.recognise(address)?)))
    }

    /// From the address of a pull request's page.
    pub fn find(&self, url: &str) -> Result<PullAddress> {
        let find = |host: &Arc<dyn CodeHost>| {
            let (repository, number) = host.recognise_pull(url.trim())?;
            Some(PullAddress { host: host.describe().id, repository, number })
        };
        let unknown = || Error::invalid("unknown_address", "This isn't a pull request on a known code host.");
        self.all().iter().find_map(find).ok_or_else(unknown)
    }

    pub(crate) fn describe(&self) -> Vec<Description> {
        self.all().iter().map(|host| host.describe()).collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullAddress {
    pub host: String,
    pub repository: String,
    pub number: u64,
}
