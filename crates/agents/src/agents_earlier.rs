//! A conversation that did not happen in this hub, such as one from an earlier version of this program.

use huxflux_kernel::{Account, AgentId, EntryId, MachineId, RepositoryId, Result, TurnId};
use huxflux_protocol::ItemKind;
use huxflux_store::Tx;
use serde_json::{Value, json};

use crate::{agents_copies::COPIED, agents_earlier_store, agents_entry_store, agents_model::AgentRecord};

#[derive(Clone, Debug)]
pub struct EarlierAgent {
    pub name: String,
    pub harness: String,
    pub account: Account,
    pub machine: MachineId,
    pub repository: Option<RepositoryId>,
    /// Where it worked, and whether it can go on there. That needs a repository.
    pub folder: Option<String>,
    pub can_use_folder: bool,
    /// What the work is compared with.
    pub base: Option<String>,
    /// Has the work so far.
    pub line: Option<String>,
    pub started_by: Option<AgentId>,
    /// Only of use in the same folder.
    pub session: Option<EarlierSession>,
    /// Oldest first.
    pub turns: Vec<EarlierTurn>,
}

/// The harness's own name for the conversation, and how much it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EarlierSession {
    pub session: String,
    pub tokens: Option<u64>,
    pub size: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EarlierTurn {
    pub message: EarlierMessage,
    pub happened: Vec<Happened>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EarlierMessage {
    pub text: String,
    /// Missing if the user wrote it.
    pub sender: Option<String>,
    pub sent_at_ms: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Happened {
    Thinking(String),
    Text(String),
    ToolCall {
        title: String,
        input: Value,
        output: Option<String>,
        failed: bool,
    },
    /// As the harness itself reported it, in the form of an entry of a turn.
    Entry {
        kind: String,
        content: Value,
    },
    /// Sent while the turn was running.
    Message(EarlierMessage),
}

/// The turns count as copied, so nothing in them is taken for work that was done here, or for the user's permission.
pub(crate) fn save_turns(tx: &Tx<'_>, agent: &AgentRecord, turns: &[EarlierTurn]) -> Result<()> {
    for EarlierTurn { message, happened } in turns {
        let (turn, id) = (TurnId::generate(), EntryId::generate());
        agents_earlier_store::add_turn(tx.connection(), turn, agent, id)?;
        save_message(tx, agent.id, turn, id, message)?;
        let at_ms = Some(message.sent_at_ms);
        for one in happened {
            let id = EntryId::generate();
            let (kind, content) = match one {
                Happened::Message(message) => {
                    save_message(tx, agent.id, turn, id, message)?;
                    continue;
                }
                Happened::Entry { kind, content } => (kind.as_str(), content.clone()),
                Happened::Thinking(text) => ("thinking", json!({ "text": text })),
                Happened::Text(text) => ("text", json!({ "text": text })),
                Happened::ToolCall { title, input, output, failed } => {
                    let status = if *failed { "failed" } else { "completed" };
                    let content = json!({
                        "toolCallId": id, "title": title, "status": status, "rawInput": input, "rawOutput": output,
                    });
                    ("tool_call", content)
                }
            };
            agents_entry_store::add_entry(
                tx.connection(),
                at_ms,
                (agent.id, turn),
                id,
                kind,
                Some(&content),
            )?;
        }
    }
    Ok(())
}

fn save_message(
    tx: &Tx<'_>,
    agent: AgentId,
    turn: TurnId,
    id: EntryId,
    message: &EarlierMessage,
) -> Result<()> {
    agents_earlier_store::add_message(tx.connection(), agent, turn, id, message)?;
    agents_entry_store::add_entry(
        tx.connection(),
        Some(message.sent_at_ms),
        (agent, turn),
        id,
        ItemKind::Message.as_str(),
        None,
    )
    .map(drop)
}

/// Tells the agent that it is somewhere else now.
pub(crate) fn say_moved(tx: &Tx<'_>, agent: AgentId, folder: Option<&str>) -> Result<()> {
    say(tx, agent, &json!({ "from": null, "folder": folder, "files": false }))
}

/// The place where it worked is gone. `has_files` if its work was saved before.
pub(crate) fn say_gone(tx: &Tx<'_>, agent: AgentId, folder: Option<&str>, has_files: bool) -> Result<()> {
    say(tx, agent, &json!({ "from": null, "folder": folder, "files": has_files, "gone": true }))
}

fn say(tx: &Tx<'_>, agent: AgentId, content: &Value) -> Result<()> {
    let Some(turn) = agents_earlier_store::last_turn(tx.connection(), agent)? else { return Ok(()) };
    let id = EntryId::generate();
    agents_entry_store::add_entry(
        tx.connection(),
        Some(tx.now().as_millisecond()),
        (agent, turn),
        id,
        COPIED,
        Some(content),
    )
    .map(drop)
}
