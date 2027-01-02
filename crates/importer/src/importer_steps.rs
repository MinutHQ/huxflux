//! Imports one thing after another. Each is saved together with a record of that, so an import can be stopped
//! anywhere and started again.

use std::collections::BTreeSet;

use huxflux_agents::{
    Choice, Choices, EarlierAgent, EarlierSession, Naming, choices, import_agent, naming, set_choices,
    set_naming,
};
use huxflux_kernel::{Account, MachineId, Result};
use huxflux_policy::Caller;
use huxflux_pulls::{CodeHosts, link_pull};
use huxflux_store::Tx;
use huxflux_tasks::{NewTask, comment_as, create_task, finish_task};
use huxflux_workspaces::{
    SetupScript, add_repository, folder_is_used, repository_in, set_repository_folder, set_setup_script,
};

use crate::{
    importer_chats_model::{ChatState, ImportedChat},
    importer_chats_store,
    importer_model::Kind,
    importer_plan::{EarlierRepository, PlannedAgent, PlannedRepository, line_prefix},
    importer_store,
    importer_talk::{Message, turns},
    importer_tasks::PlannedTask,
};

/// The import counts as the user's own work, because only the user can start it.
const BY: Caller = Caller::User;

/// What an earlier ID is here, if it was imported.
fn ours<T: std::str::FromStr>(tx: &Tx<'_>, kind: Kind, earlier: Option<&String>) -> Result<Option<T>> {
    let Some(earlier) = earlier else { return Ok(None) };
    Ok(importer_store::find(tx.connection(), kind, earlier)?.and_then(|id| id.parse().ok()))
}

pub(crate) fn repository(tx: &mut Tx<'_>, machine: MachineId, new: &PlannedRepository) -> Result<()> {
    let known =
        new.folder.as_deref().map(|folder| repository_in(tx.connection(), machine, folder)).transpose()?;
    let id = if let Some(id) = known.flatten() {
        // The user added it here before, so it stays as it is.
        id
    } else {
        let id = add_repository(tx, BY, &new.name, None)?;
        if let Some(folder) = &new.folder {
            set_repository_folder(tx, BY, id, machine, folder)?;
        }
        if let Some(script) = &new.setup {
            set_setup_script(tx, BY, id, SetupScript { script: script.clone(), wait: true })?;
        }
        id
    };
    importer_store::add(tx.connection(), Kind::Repository, &new.id, &id.to_string())
}

pub(crate) struct Conversation {
    pub(crate) agent: PlannedAgent,
    pub(crate) messages: Vec<Message>,
    /// How much its session holds, and how much fits.
    pub(crate) context: Option<(u64, u64)>,
}

/// Returns whether it had to leave its folder, because another worker is there by now.
pub(crate) fn conversation(
    tx: &mut Tx<'_>,
    machine: MachineId,
    hosts: &CodeHosts,
    new: Conversation,
) -> Result<bool> {
    let Conversation { agent, messages, context } = new;
    let used = agent.folder.as_deref().filter(|_| agent.stays);
    let used = used.map(|folder| folder_is_used(tx.connection(), machine, folder)).transpose()?;
    let must_move = used == Some(true);
    let session = |session| EarlierSession {
        session,
        tokens: context.map(|(tokens, _)| tokens),
        size: context.map(|(_, size)| size),
    };
    let earlier = EarlierAgent {
        name: agent.name,
        harness: agent.harness,
        account: Account::First,
        machine,
        repository: ours(tx, Kind::Repository, agent.repository.as_ref())?,
        folder: agent.folder,
        can_use_folder: agent.stays && !must_move,
        base: agent.base,
        line: agent.line,
        started_by: ours(tx, Kind::Agent, agent.started_by.as_ref())?,
        session: agent.session.map(session),
        turns: turns(messages, agent.began_ms),
    };
    let (harness, session) = (earlier.harness.clone(), earlier.session.clone());
    let (folder, title) = (earlier.folder.clone().unwrap_or_default(), earlier.name.clone());
    let id = import_agent(tx, BY, earlier)?;
    if let Some(EarlierSession { session, .. }) = session {
        // The harness has this chat too, and lists it with its others.
        let chat = ImportedChat {
            import: None,
            position: 0,
            machine,
            harness,
            account: Account::First,
            session,
            title: Some(title),
            folder,
            changed_at_ms: None,
            stay: false,
            state: ChatState::Done,
            problem: None,
            code: None,
            can_try_again: false,
            agent: Some(id),
            asked_at_ms: tx.now().as_millisecond(),
        };
        importer_chats_store::save(tx.connection(), &chat)?;
    }
    if let Some(address) = agent.pull.and_then(|pull| hosts.find(&pull).ok()) {
        link_pull(tx, BY, id, address)?;
    }
    importer_store::add(tx.connection(), Kind::Agent, &agent.id, &id.to_string())?;
    Ok(must_move)
}

pub(crate) fn task(tx: &mut Tx<'_>, new: &PlannedTask) -> Result<()> {
    let others = new.depends_on.iter().map(|other| ours(tx, Kind::Task, Some(other)));
    let depends_on = others.collect::<Result<BTreeSet<_>>>()?.into_iter().flatten().collect();
    let created = NewTask {
        title: new.name.clone(),
        text: new.text.clone(),
        link: new.link.clone(),
        repository: ours(tx, Kind::Repository, new.repository.as_ref())?,
        depends_on,
        ..NewTask::default()
    };
    let id = create_task(tx, BY, created)?;
    for (author, text) in &new.notes {
        comment_as(
            tx,
            id,
            author.as_ref().map_or_else(|| BY.name(), |name| format!("earlier:{name}")),
            text,
        )?;
    }
    if new.is_done {
        finish_task(tx, BY, id)?;
    }
    importer_store::add(tx.connection(), Kind::Task, &new.id, &id.to_string())
}

/// Only where the user hasn't chosen anything here yet.
pub(crate) fn settings(
    tx: &mut Tx<'_>,
    repositories: &[EarlierRepository],
    harness: Option<String>,
) -> Result<()> {
    let now = choices(tx.connection(), None)?;
    if let (None, Some(harness)) = (&now.default, harness) {
        let default = Some(Choice { harness, account: None, model: None, effort: None });
        unless_refused(set_choices(tx, BY, None, Choices { default, ..now }));
    }
    let naming = naming(tx.connection())?;
    if let Some(line_prefix) = line_prefix(repositories)
        && naming.line_prefix == Naming::default().line_prefix
    {
        unless_refused(set_naming(tx, BY, Naming { line_prefix, ..naming }));
    }
    importer_store::add(tx.connection(), Kind::Settings, "all", "done")
}

/// The default here is fine too, so a value that this hub doesn't accept changes nothing.
fn unless_refused(result: Result<()>) {
    if let Err(error) = result {
        tracing::info!("an earlier setting was left out: {error}");
    }
}
