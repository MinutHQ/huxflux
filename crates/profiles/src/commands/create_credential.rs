use huxflux_kernel::{CredentialId, Error, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    profiles_credentials::{CredentialContent, NewCredential, check_secret},
    profiles_credentials_store::{add, change, credentials},
};

pub fn create_credential(tx: &mut Tx<'_>, caller: Caller, new: NewCredential) -> Result<CredentialId> {
    let id = CredentialId::generate();
    let content = allowed(tx, caller, id, new.content)?;
    add(tx.connection(), id, &content, check_secret(new.secret.as_deref().unwrap_or_default())?)?;
    tell(tx, caller, "credential.created", id, &content)?;
    Ok(id)
}

/// Agents that use it get the new one from their next turn on.
pub fn update_credential(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: CredentialId,
    new: NewCredential,
) -> Result<()> {
    let content = allowed(tx, caller, id, new.content)?;
    change(tx.connection(), id, &content, new.secret.as_deref().map(check_secret).transpose()?)?;
    tell(tx, caller, "credential.changed", id, &content)
}

fn allowed(
    tx: &Tx<'_>,
    caller: Caller,
    id: CredentialId,
    content: CredentialContent,
) -> Result<CredentialContent> {
    caller.require_user()?;
    let content = content.checked()?;
    if credentials(tx.connection())?.iter().any(|one| one.id != id && one.content.name == content.name) {
        let text = format!("There already is a credential called \"{}\".", content.name);
        return Err(Error::conflict("name_taken", text));
    }
    Ok(content)
}

fn tell(
    tx: &mut Tx<'_>,
    caller: Caller,
    kind: &'static str,
    id: CredentialId,
    content: &CredentialContent,
) -> Result<()> {
    let data = serde_json::json!({ "id": id, "content": content });
    tx.publish(NewEvent { topic: "profiles".into(), kind, actor: Some(caller.name()), data })
}
