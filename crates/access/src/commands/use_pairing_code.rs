use huxflux_kernel::{Error, Result};
use huxflux_store::Tx;

use crate::{access_model::Device, access_secrets::hash_code, access_store};

pub(crate) const INVALID_CODE: &str = "invalid_code";

/// Call it in the transaction that adds the device, so that a failure doesn't use up the code.
pub fn use_pairing_code(tx: &mut Tx<'_>, code: &str, device: Device) -> Result<()> {
    let now = tx.now().as_millisecond();
    if access_store::use_code(tx.connection(), &hash_code(code), device, now)? {
        return Ok(());
    }
    Err(Error::denied(INVALID_CODE, "The code is wrong, used or expired. Create a new one."))
}
