//! What goes on at the moment. None of it is worth saving, because the hub begins again with what is saved.

use std::{
    collections::BTreeMap,
    fmt,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use huxflux_kernel::{Error, MachineId, Result};
use huxflux_protocol::{MachineUpdate, UpdateStep};
use huxflux_releases::{Order, Programs, Source, Version};
use huxflux_store::{NewEvent, Store, Tx};
use jiff::Timestamp;
use tokio::sync::Notify;

use crate::{
    updates_events::{TOPIC, UpdateEvent},
    updates_model::{Found, FoundRelease},
    updates_store::{choices, save_found},
};

pub(crate) const NO_SOURCE: &str = "This Huxflux has no place to look for updates.";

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
    /// What clients heard of last.
    told: Mutex<Now>,
    /// Only one looks at a time.
    looking: tokio::sync::Mutex<()>,
    pub(crate) wake: Notify,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Now {
    pub(crate) step: Option<UpdateStep>,
    pub(crate) problem: Option<String>,
    pub(crate) machines: BTreeMap<MachineId, MachineUpdate>,
    /// When the last change of the hub's version ended. The process around the hub decides that.
    pub(crate) ended: Option<Timestamp>,
}

impl fmt::Debug for Updates {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Updates").field(&self.0.ways.version).finish()
    }
}

impl Updates {
    pub fn new(ways: Ways) -> Self {
        let (now, told) = (Mutex::default(), Mutex::default());
        let (looking, wake) = (tokio::sync::Mutex::default(), Notify::new());
        Self(Arc::new(Going { ways, now, told, looking, wake }))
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
            return Err(Error::conflict("no_source", NO_SOURCE));
        };
        let _one = self.0.looking.lock().await;
        let channel = store.read(choices).await?.channel(self.version());
        let newest = source.newest(channel).await;
        self.now().problem = newest.as_ref().err().map(|error| error.message().to_owned());
        if newest.is_err() {
            self.tell(store).await?;
        }
        let release = newest?.map(|(release, signed)| FoundRelease {
            version: release.version,
            released_at_ms: release.released_at.as_millisecond(),
            signed,
        });
        let at_ms = store.clock.now().as_millisecond();
        let save = move |tx: &mut Tx<'_>| {
            save_found(tx.connection(), &Found { channel, at_ms, release })?;
            changed(tx)
        };
        store.write(save).await
    }

    /// Tells clients if something is different now.
    pub(crate) async fn tell(&self, store: &Store) -> Result<()> {
        let now = self.now().clone();
        if *self.told() == now {
            return Ok(());
        }
        store.write(changed).await?;
        *self.told() = now;
        Ok(())
    }

    fn told(&self) -> MutexGuard<'_, Now> {
        self.0.told.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(crate) fn changed(tx: &mut Tx<'_>) -> Result<()> {
    tx.publish(NewEvent::new(TOPIC, None, &UpdateEvent::Changed {})?)
}
