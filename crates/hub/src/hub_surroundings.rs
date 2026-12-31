//! What sandboxes elsewhere need from this hub: a way to reach it, and somewhere for their work.

use huxflux_kernel::{Error, MachineId, Result, is_protected};
use huxflux_remote::{Remote, way_to_hub};
use huxflux_sandboxes::{Door, Surroundings};
use huxflux_store::Store;
use huxflux_workspaces::Rescue;
use url::Url;

#[derive(Clone)]
pub(crate) struct Around {
    pub(crate) store: Store,
    pub(crate) remote: Remote,
    pub(crate) rescue: Rescue,
    /// Without a relay.
    pub(crate) address: Option<Url>,
}

fn door(address: String, place: &Url) -> Result<Door> {
    let name = place.host_str().unwrap_or_default();
    let host = place.port().map_or(name.to_owned(), |port| format!("{name}:{port}")).parse()?;
    Ok(Door { address, host })
}

#[async_trait::async_trait]
impl Surroundings for Around {
    async fn door(&self, machine: MachineId) -> std::result::Result<Door, String> {
        let found = match &self.address {
            Some(address) if is_protected(address) => door(address.to_string(), address),
            Some(_) => Err(Error::invalid("invalid_address", "The hub's address has to start with https.")),
            None => {
                let remote = self.remote.clone();
                let way = self.store.read(move |connection| way_to_hub(connection, &remote, machine)).await;
                way.and_then(|way| door(way.to_string(), &way.relay))
            }
        };
        found.map_err(|error| error.message().to_owned())
    }

    async fn has_unsaved(&self, machine: MachineId) -> Result<bool> {
        self.rescue.has_unsaved(machine).await
    }

    async fn can_save(&self, machine: MachineId) -> Result<()> {
        self.rescue.can_save(machine).await
    }

    async fn save_work(&self, machine: MachineId) -> Result<()> {
        self.rescue.save(machine).await
    }
}
