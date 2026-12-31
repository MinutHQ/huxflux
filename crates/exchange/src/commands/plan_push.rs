use huxflux_artifacts::{artifact, manifest_for};
use huxflux_commonartifacts::Description;
use huxflux_kernel::{ArtifactId, Error, Result, Token};
use huxflux_policy::{Action, Attempt, Attempted, Caller, Decision, authorize};
use huxflux_store::{NewEvent, Tx};
use serde_json::json;

use crate::{
    exchange_model::{NewHome, no_home, server_not_found},
    exchange_pushes_model::Push,
    exchange_pushes_store as pushes,
    exchange_servers::plain,
    exchange_store as store,
};

pub(crate) const PUSH_PLANNED: &str = "artifact.push_planned";
/// What the user sees of the files before they agree.
const NAMED: usize = 10;

/// Plans to send the newest version to its home, or to a new one. What an agent plans waits for the user, unless
/// they decided otherwise.
pub(crate) fn plan_push(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: ArtifactId,
    to: Option<NewHome>,
) -> Result<Attempted<Push>> {
    let agent = match caller {
        Caller::User => None,
        Caller::Agent(subject) => Some(subject.agent),
        Caller::Outside(_) => return Err(Error::denied("not_allowed", "This isn't yours to share.")),
    };
    let details = artifact(tx.connection(), caller, id)?;
    let version = details.artifact.version;
    let made = details.versions.iter().find(|one| one.number == version);
    let made = made.ok_or_else(|| Error::not_found("version_not_found", "There is no such version."))?;
    if agent.is_some() && made.is_foreign() {
        // It was shown to the agent, not given to it to pass on.
        return Err(Error::denied(
            "not_yours",
            "The newest version came from elsewhere. Only the user can share it.",
        ));
    }
    let link = store::link(tx.connection(), id)?;
    let place_name = to.as_ref().map(|to| to.space_name.clone());
    let (server, space, place) = match (link, to) {
        (Some(_), Some(_)) => {
            let text = "It has a home already. To have another one, make a copy of it first.";
            return Err(Error::conflict("has_home", text));
        }
        (None, None) => return Err(no_home()),
        (Some(link), None) => (link.server, None, link.remote),
        (None, Some(NewHome { server, space, .. })) => (server, Some(space.clone()), space),
    };
    let known = store::server(tx.connection(), server)?.ok_or_else(server_not_found)?;
    known.needs(Description::PUSH)?;
    if agent.is_some() {
        let (manifest, _) = manifest_for(tx.connection(), caller, id, version)?;
        let mut files: Vec<_> = manifest.files.iter().take(NAMED).map(|file| file.path.as_str()).collect();
        let more = manifest.files.len().saturating_sub(NAMED);
        let more = (more > 0).then(|| format!("and {more} more"));
        files.extend(more.as_deref());
        let what = if space.is_some() { "as a new artifact" } else { "as a new version" };
        let summary = format!(
            "Send {} to {} ({}) {what}: {}",
            plain(&details.artifact.title),
            place_name.as_ref().unwrap_or(&known.name),
            known.url,
            files.join(", ")
        );
        // Exactly this content to exactly this place.
        let target = format!("{id}:{}>{server}:{place}", made.hash);
        let attempt = Attempt { action: Action::PushArtifact, target, summary, passed_gates: Vec::new() };
        match authorize(tx, caller, attempt)? {
            Decision::Allowed => {}
            decision => return Ok(Attempted::NotAllowed(decision)),
        }
    }
    let key = Token::generate("push")?.reveal().to_owned();
    let new = Push { key, artifact: id, server, space, version, agent, failures: 0 };
    if let Some(same) = pushes::same(tx.connection(), &new)? {
        return Ok(Attempted::Done(same));
    }
    // The user's own is sent at once, while they wait.
    let due_at_ms = agent.map(|_| tx.now().as_millisecond());
    pushes::add(tx.connection(), &new, due_at_ms)?;
    if agent.is_some() {
        tx.publish(NewEvent {
            topic: format!("artifact:{id}"),
            kind: PUSH_PLANNED,
            actor: Some(caller.name()),
            data: json!({ "id": id, "server": server, "version": version }),
        })?;
    }
    Ok(Attempted::Done(new))
}
