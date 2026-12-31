//! What sandboxes elsewhere need from this hub: a way to reach it, and somewhere for their work.

use huxflux_kernel::{Error, MachineId, Result};
use huxflux_sandboxes::{Door, Surroundings};

pub(crate) struct Around;

#[async_trait::async_trait]
impl Surroundings for Around {
    async fn door(&self) -> std::result::Result<Door, String> {
        Err("A sandbox elsewhere can't reach this hub yet.".into())
    }

    async fn save_work(&self, _: MachineId) -> Result<()> {
        Err(Error::conflict("unsaved_work", "This hub can't save work from there yet."))
    }
}
