use huxflux_kernel::{Error, ProfileId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    profiles_model::ProfileContent, profiles_queries::used, profiles_standard::NAME, profiles_store,
};

pub fn create_profile(tx: &mut Tx<'_>, caller: Caller, content: ProfileContent) -> Result<ProfileId> {
    let id = ProfileId::generate();
    save(tx, caller, id, content, "profile.created")?;
    Ok(id)
}

pub(crate) fn save(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: ProfileId,
    content: ProfileContent,
    kind: &'static str,
) -> Result<()> {
    caller.require_user()?;
    let content = content.checked()?;
    // Fails if one of them doesn't exist.
    used(tx.connection(), &content)?;
    let same = profiles_store::id_of(tx.connection(), &content.name)?;
    if content.name == NAME || same.is_some_and(|same| same != id) {
        let text = format!("There already is a profile called \"{}\".", content.name);
        return Err(Error::conflict("name_taken", text));
    }
    profiles_store::save_profile(tx.connection(), id, &content)?;
    let data = serde_json::json!({ "id": id, "content": content });
    tx.publish(NewEvent { topic: "profiles".into(), kind, actor: Some(caller.name()), data })
}
