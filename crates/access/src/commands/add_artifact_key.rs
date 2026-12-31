use huxflux_kernel::{ArtifactKeyId, Result, Token, check_name};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    access_artifact_keys_model::{ArtifactKey, KeyContent},
    access_artifact_keys_queries::KIND,
    access_artifact_keys_store as store,
};

/// Returns the key too. Only its hash is saved, so it can't be shown again.
pub fn add_artifact_key(tx: &mut Tx<'_>, caller: Caller, new: KeyContent) -> Result<(ArtifactKeyId, String)> {
    caller.require_user()?;
    new.check()?;
    let KeyContent { name, reach, can } = new;
    let (id, name) = (ArtifactKeyId::generate(), check_name(&name)?.to_owned());
    let created_at_ms = tx.now().as_millisecond();
    let one = ArtifactKey { id, name, reach, can, created_at_ms, last_used_at_ms: None };
    let token = Token::generate(KIND)?;
    store::add(tx.connection(), &one, &token.hash())?;
    tx.publish(NewEvent {
        topic: format!("artifact-key:{id}"),
        kind: "artifact_key.added",
        actor: Some(caller.name()),
        data: serde_json::to_value(&one)?,
    })?;
    Ok((id, token.reveal().to_owned()))
}
