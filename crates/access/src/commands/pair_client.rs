use huxflux_kernel::{ClientId, Result};
use huxflux_store::Tx;

use crate::{
    access_model::Device,
    commands::{add_client::save, use_pairing_code::use_pairing_code},
};

/// Returns the client's token. Only its hash is saved, so it can't be shown again.
pub fn pair_client(tx: &mut Tx<'_>, code: &str, name: &str) -> Result<(ClientId, String)> {
    use_pairing_code(tx, code, Device::Client)?;
    save(tx, name)
}
