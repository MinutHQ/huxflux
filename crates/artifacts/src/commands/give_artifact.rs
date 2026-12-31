use huxflux_agents::agent;
use huxflux_kernel::{AgentId, ArtifactId, Error, ProjectId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;

use crate::{artifacts_access::Given, artifacts_queries::find, artifacts_sharing_store};

/// Who gets something that no agent of this hub made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Receiver {
    Agent(AgentId),
    /// Everyone in it, now and later.
    Project(ProjectId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Gift {
    /// Takes it back.
    Nothing,
    Read,
    /// They can also make new versions of it.
    Write,
}

/// Who has got it, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct GivenTo {
    pub receiver: Receiver,
    pub gift: Gift,
}

/// Its home has to allow agents too, or they still don't see it.
pub fn give_artifact(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: ArtifactId,
    GivenTo { receiver, gift }: GivenTo,
) -> Result<()> {
    caller.require_user()?;
    find(tx.connection(), caller, id)?;
    let to = match receiver {
        Receiver::Agent(receiver) => {
            if gift != Gift::Nothing && agent(tx.connection(), receiver)?.connection.is_some() {
                let text = "This agent works for another system, and what you can see is only for you.";
                return Err(Error::denied("works_for_others", text));
            }
            receiver.to_string()
        }
        Receiver::Project(project) => project.to_string(),
    };
    let given = match gift {
        Gift::Nothing => None,
        Gift::Read => Some(Given::Read),
        Gift::Write => Some(Given::Write),
    };
    artifacts_sharing_store::give(tx.connection(), id, &to, given)?;
    tx.publish(NewEvent {
        topic: format!("artifact:{id}"),
        kind: "artifact.given",
        actor: Some(caller.name()),
        data: json!({ "id": id, "receiver": receiver, "gift": gift }),
    })
}
