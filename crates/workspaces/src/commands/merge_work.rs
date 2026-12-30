use huxflux_kernel::{Error, MergeId, Result, WorkspaceId};
use huxflux_machines::send_command;
use huxflux_policy::{Action, Attempt, Attempted, Caller, Decision, Subject, authorize};
use huxflux_protocol::MERGE;
use huxflux_store::Tx;

use crate::{
    workspaces_lines_store,
    workspaces_merges::{Merge, MergeState, NewMerge, check_line, publish},
    workspaces_model::WorkspaceState,
    workspaces_store,
};

/// Asks the machine to merge. `passed_gates` must come from the hub's own records about this revision.
pub fn merge_work(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: WorkspaceId,
    new: NewMerge,
    passed_gates: Vec<String>,
) -> Result<Attempted<MergeId>> {
    let NewMerge { into, revision, start } = new;
    let into = check_line(&into)?;
    let start = start.as_deref().map(check_line).transpose()?;
    let workspace = workspaces_store::workspace(tx.connection(), id)?
        .ok_or_else(|| Error::not_found("workspace_not_found", "There is no such workspace."))?;
    if workspace.state != WorkspaceState::Ready {
        return Err(Error::conflict("workspace_not_ready", "The workspace is not ready."));
    }
    if workspaces_store::is_merging(tx.connection(), id)? {
        return Err(Error::conflict("already_merging", "Wait until the last merge has ended."));
    }
    let own = match (caller, workspace.repository) {
        (Caller::Agent(Subject { project: Some(project), .. }), Some(repository)) => {
            workspaces_lines_store::line(tx.connection(), project, repository)?.filter(|own| own.line == into)
        }
        _ => None,
    };
    if let Some(own) = &own {
        own.check_machine(workspace.machine)?;
    }
    let name = workspace.line.clone().unwrap_or_else(|| id.to_string());
    if caller != Caller::User {
        // An approval covers what the user saw, and not what is added later.
        let revision = revision
            .as_deref()
            .ok_or_else(|| Error::invalid("revision_missing", "Say exactly which revision to merge."))?;
        let attempt = Attempt {
            // Any other line could be the main one, so it gets the strictest rule.
            action: if own.is_some() { Action::MergeIntegration } else { Action::MergeMain },
            target: format!("{revision} of {id} into {into} from {start:?}"),
            summary: format!("Merge {name} into {into}."),
            passed_gates,
        };
        match authorize(tx, caller, attempt)? {
            Decision::Allowed => {}
            decision => return Ok(Attempted::NotAllowed(decision)),
        }
    }
    // If the project's line isn't there yet, it begins as exactly this work.
    let start = start.or_else(|| own.and(revision.clone()));
    let content = huxflux_protocol::Merge {
        workspace: id,
        revision: revision.clone(),
        into: into.clone(),
        start,
        message: format!("Merge {name} into {into}"),
    };
    let command = send_command(tx, workspace.machine, MERGE, serde_json::to_value(content)?)?;
    let merge = Merge {
        id: MergeId::generate(),
        workspace: id,
        into,
        work: revision,
        state: MergeState::Merging,
        revision: None,
        conflicts: Vec::new(),
        failure: None,
        asked_by: caller.name(),
        created_at_ms: tx.now().as_millisecond(),
    };
    workspaces_store::add_merge(tx.connection(), &merge, command)?;
    publish(tx, &merge, Some(caller.name()))?;
    Ok(Attempted::Done(merge.id))
}
