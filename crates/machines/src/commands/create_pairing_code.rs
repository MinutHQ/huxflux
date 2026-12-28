use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    machines_model::{PAIRING_CODE_LIFETIME_MS, PairingCode, check_user},
    machines_secrets, machines_store,
};

/// Works once, for ten minutes. The code is short, so whoever serves `pair_machine` must limit attempts.
pub fn create_pairing_code(tx: &mut Tx<'_>, caller: Caller) -> Result<PairingCode> {
    check_user(caller)?;
    let code = machines_secrets::new_code()?;
    let expires_at_ms = tx.now().as_millisecond() + PAIRING_CODE_LIFETIME_MS;
    machines_store::add_code(tx.connection(), &machines_secrets::hash_code(&code), expires_at_ms)?;
    Ok(PairingCode { code, expires_at_ms })
}
