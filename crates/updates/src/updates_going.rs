//! What goes on at the moment. None of it is worth saving, because the hub begins again with what is saved.

use std::{
    collections::BTreeMap,
    fmt,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use huxflux_kernel::{Error, MachineId, Result};
use huxflux_protocol::{MachineUpdate, UpdateStep};
use huxflux_releases::{Order, Programs, Source, Version};
use huxflux_store::Store;
use tokio::sync::Notify;

use crate::{
    updates_model::{Found, FoundRelease},
    updates_store::{choices, save_found},
};

/// What the program around the hub gives for it.
#[derive(Clone)]
pub struct Ways {
    pub version: Version,
    /// Missing for a program that somebody made without a place for updates.
    pub source: Option<Source>,
    pub programs: Programs,
    /// Why the hub can't change to another version, for the user.
    pub cannot: Option<String>,
    /// Passes an order on to the process that started the hub.
    pub order: Arc<dyn Fn(Order) + Send + Sync>,
}

/// Copies are the same.
#[derive(Clone)]
pub struct Updates(pub(crate) Arc<Going>);

pub(crate) struct Going {
    pub(crate) ways: Ways,
    now: Mutex<Now>,
    /// Only one looks at a time.
    looking: tokio::sync::Mutex<()>,
    pub(crate) wake: Notify,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Now {
    pub(crate) step: Option<UpdateStep>,
    pub(crate) problem: Option<String>,
    pub(crate) machines: BTreeMap<MachineId, MachineUpdate>,
}

impl fmt::Debug for Updates {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Updates").field(&self.0.ways.version).finish()
    }
}

impl Updates {
    pub fn new(ways: Ways) -> Self {
        let (now, looking, wake) = (Mutex::default(), tokio::sync::Mutex::default(), Notify::new());
        Self(Arc::new(Going { ways, now, looking, wake }))
    }

    pub(crate) fn version(&self) -> &Version {
        &self.0.ways.version
    }

    pub(crate) fn cannot(&self) -> Option<&str> {
        self.0.ways.cannot.as_deref()
    }

    pub(crate) fn now(&self) -> MutexGuard<'_, Now> {
        self.0.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn failed(&self, error: &Error) {
        let mut now = self.now();
        (now.step, now.problem) = (None, Some(error.message().to_owned()));
    }

    /// Asks whether there is another version. What went wrong is also kept for the state.
    pub(crate) async fn look(&self, store: &Store) -> Result<()> {
        let Some(source) = &self.0.ways.source else {
            return Err(Error::conflict("no_source", "This Huxflux has no place to look for updates."));
        };
        let _one = self.0.looking.lock().await;
        let channel = store.read(choices).await?.channel(self.version());
        let newest = source.newest(channel).await;
        self.now().problem = newest.as_ref().err().map(|error| error.message().to_owned());
        let release = newest?.map(|(release, signed)| FoundRelease {
            version: release.version,
            released_at_ms: release.released_at.as_millisecond(),
            signed,
        });
        let at_ms = store.clock.now().as_millisecond();
        store.write(move |tx| save_found(tx.connection(), &Found { channel, at_ms, release })).await
    }
}
