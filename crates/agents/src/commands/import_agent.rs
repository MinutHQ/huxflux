use std::collections::BTreeMap;

use huxflux_kernel::{Account, AgentId, Result, check_name};
use huxflux_policy::Caller;
use huxflux_store::Tx;
use huxflux_workspaces::{EarlierWork, adopt_workspace, plan_workspace};

use crate::{
    agents_earlier::{EarlierAgent, save_turns, say_moved},
    agents_entry_store, agents_harness_store,
    agents_model::AgentRecord,
    agents_naming::NameSource,
    agents_reading_flow::read_up_to,
    agents_sessions::HarnessSession,
    commands::create_agent::{add, own_line},
};

/// Adds an agent with a conversation from somewhere else. It goes on when the user writes to it.
pub fn import_agent(tx: &mut Tx<'_>, caller: Caller, earlier: EarlierAgent) -> Result<AgentId> {
    caller.require_user()?;
    let id = AgentId::generate();
    let name = check_name(&earlier.name)?.to_owned();
    let used = earlier.repository.zip(earlier.folder.as_deref().filter(|_| earlier.can_use_folder));
    let stays = used.is_some();
    let workspace = if let Some((repository, folder)) = used {
        adopt_workspace(tx, caller, earlier.machine, repository, folder, earlier.base)?
    } else {
        let line = earlier.repository.map(|_| own_line(tx, id, &name)).transpose()?;
        let EarlierAgent { repository, base, line: from, machine, .. } = earlier;
        plan_workspace(tx, caller, machine, EarlierWork { repository, base, from, line })?
    };
    let agent = AgentRecord {
        id,
        name,
        name_source: NameSource::User,
        harness: earlier.harness,
        account: Account::First,
        machine: earlier.machine,
        workspace,
        started_by: earlier.started_by,
        connection: None,
        settings: BTreeMap::new(),
        chosen_because: None,
    };
    add(tx, caller, &agent, None, None)?;
    save_turns(tx, &agent, &earlier.turns)?;
    if !stays {
        // No harness goes on with a session in another folder, so it gets everything handed over.
        say_moved(tx, id, earlier.folder.as_deref())?;
    } else if let Some(session) = earlier.session {
        let known = HarnessSession {
            session: Some(session.session),
            fork_at: None,
            seen: agents_entry_store::newest(tx.connection(), id, None)?,
            tokens: session.tokens,
            size: session.size,
        };
        agents_harness_store::save_session(tx.connection(), id, &agent.seat(), &known)?;
    }
    read_up_to(tx, id, u64::MAX)?;
    Ok(id)
}
