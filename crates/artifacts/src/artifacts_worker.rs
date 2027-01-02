//! What the agents of this hub reach of what pages save.

use huxflux_agents::agent;
use huxflux_commonartifacts::{Agent, Right, Rights};
use huxflux_kernel::{ArtifactId, Error, Result};
use huxflux_policy::{Caller, Subject};
use huxflux_store::Tx;
use huxflux_tools::{is_on, turn_tools};
use rusqlite::Connection;

use crate::{
    artifacts_model::{Artifact, artifact_not_found},
    artifacts_queries::{artifact_with_number, find, reach},
    artifacts_store,
    artifacts_tools::TOOL_NAMES,
    artifacts_visitor::Visitor,
};

/// The tool itself is where other servers can be asked too.
pub const DATA_TOOL: &str = "artifact_data";

/// Lets agents have the tool only as long as it is good for something, because each of their turns pays for it.
pub fn offer_data_tool(tx: &mut Tx<'_>) -> Result<()> {
    let is_wanted = is_on(tx.connection(), TOOL_NAMES[1])? && artifacts_store::any_saves(tx.connection())?;
    turn_tools(tx, &[DATA_TOOL], is_wanted)
}

/// The artifact with this number, and as whom this agent asks for what its page saves.
pub fn worker_asks(
    connection: &Connection,
    caller: Caller,
    number: u32,
) -> Result<(ArtifactId, Visitor, Rights)> {
    let Caller::Agent(subject) = caller else {
        return Err(Error::denied("agents_only", "Only agents use this."));
    };
    let known = artifact_with_number(connection, caller, number)?;
    let can = worker_rights(connection, subject, known.id)?.1;
    let agent = Agent { name: agent(connection, subject.agent)?.name, ..Agent::default() };
    Ok((known.id, Visitor { worker: Some(subject), agent: Some(agent), system: None }, can))
}

/// What the user lets it do: whoever may make a new version may also save something. A home elsewhere has its own say.
pub(crate) fn worker_rights(
    connection: &Connection,
    subject: Subject,
    id: ArtifactId,
) -> Result<(Artifact, Rights)> {
    let seen = find(connection, Caller::Agent(subject), id)?;
    let newest = artifacts_store::artifact(connection, id)?.ok_or_else(artifact_not_found)?;
    if seen.version != newest.version {
        let text = "The user has a newer version from another system, which you can't see. Ask the user.";
        return Err(Error::conflict("newer_elsewhere", text));
    }
    let writes = reach(connection, subject, &newest)?.write;
    let most = [Right::Read, Right::Use, Right::Write].into_iter();
    Ok((newest, most.filter(|right| writes || *right == Right::Read).collect()))
}
