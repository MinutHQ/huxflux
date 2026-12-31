use huxflux_commonartifacts::Rights;
use huxflux_kernel::{ArtifactId, Error, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};
use serde_json::json;

use crate::{artifacts_model::Origin, artifacts_queries::find, artifacts_sharing_store};

/// What the user's agents in other systems may do. For something that came from there, this also counts for the
/// agents of this hub.
pub fn allow_agents(tx: &mut Tx<'_>, caller: Caller, id: ArtifactId, agents: &Rights) -> Result<()> {
    caller.require_user()?;
    if find(tx.connection(), caller, id)?.origin == Origin::Elsewhere {
        let text = "Only the server that this artifact is from can change who sees it.";
        return Err(Error::conflict("not_the_home", text));
    }
    artifacts_sharing_store::set_agents(tx.connection(), id, agents)?;
    tx.publish(NewEvent {
        topic: format!("artifact:{id}"),
        kind: "artifact.access_changed",
        actor: Some(caller.name()),
        data: json!({ "id": id, "agents": agents }),
    })
}
