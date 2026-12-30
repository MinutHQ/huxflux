use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    access_model::{Device, PAIRING_CODE_LIFETIME_MS, PairingCode},
    access_secrets, access_store,
};

/// Works once, for ten minutes. The code is short, so use it only behind `Attempts`.
pub fn create_pairing_code(tx: &mut Tx<'_>, caller: Caller, device: Device) -> Result<PairingCode> {
    caller.require_user()?;
    let code = access_secrets::new_code()?;
    let expires_at_ms = tx.now().as_millisecond() + PAIRING_CODE_LIFETIME_MS;
    access_store::add_code(tx.connection(), &access_secrets::hash_code(&code), device, expires_at_ms)?;
    Ok(PairingCode { code, expires_at_ms })
}
