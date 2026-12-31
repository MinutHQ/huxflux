use huxflux_kernel::{CredentialId, Result};
use huxflux_machines::{machines, send_command};
use huxflux_policy::Caller;
use huxflux_profiles::remove_credential;
use huxflux_protocol::{FORGET_CREDENTIAL, ForgetCredential};
use huxflux_sandboxes::is_sandbox;
use huxflux_store::Tx;

/// Counts at once, also for programs that are running. What a program could read, it may still know.
/// A machine that is away does it when it is back. For sandboxes, the hub does it outside of them.
pub fn delete_credential(tx: &mut Tx<'_>, caller: Caller, id: CredentialId) -> Result<()> {
    if !remove_credential(tx, caller, id)? {
        return Ok(());
    }
    for machine in machines(tx.connection())? {
        if !is_sandbox(tx.connection(), machine.id)? {
            send_command(tx, machine.id, FORGET_CREDENTIAL, serde_json::to_value(ForgetCredential { id })?)?;
        }
    }
    Ok(())
}
