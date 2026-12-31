use huxflux_kernel::{ArtifactKeyId, Error, Result, check_name};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    access_artifact_keys_model::{ArtifactKey, KeyContent},
    access_artifact_keys_store as store,
};

/// Each action reads what the key may do, so this counts from now on.
pub fn change_artifact_key(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: ArtifactKeyId,
    new: KeyContent,
) -> Result<()> {
    caller.require_user()?;
    new.check()?;
    let one = store::find(tx.connection(), id)?.ok_or_else(key_not_found)?;
    let KeyContent { name, reach, can } = new;
    let one = ArtifactKey { name: check_name(&name)?.to_owned(), reach, can, ..one };
    store::save(tx.connection(), &one)?;
    tx.publish(NewEvent {
        topic: format!("artifact-key:{id}"),
        kind: "artifact_key.changed",
        actor: Some(caller.name()),
        data: serde_json::to_value(&one)?,
    })
}

pub(crate) fn key_not_found() -> Error {
    Error::not_found("artifact_key_not_found", "There is no such key.")
}
