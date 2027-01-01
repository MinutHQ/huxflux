//! What the hub knows about an agent's program. It is told again only if something changed.

use huxflux_kernel::{AgentId, EntryId, Result, TurnId};
use huxflux_protocol::{
    AGENT_COMMANDS, AGENT_SETTINGS, AGENT_TITLE, AgentCommands, AgentSettings, AgentTitle, ItemKind,
    OfferedCommand, TURN_ENTRY, TurnEntry,
};
use serde_json::{Value, json};

use crate::{runner_buffer::Write, runner_commands::Tools, runner_program::Program};

#[derive(Default)]
pub(crate) struct Told {
    /// With the harness that they belong to.
    settings: Option<(String, Value)>,
    commands: Option<(String, Vec<OfferedCommand>)>,
}

impl Told {
    /// For a new program. Its commands are told again even if they are the same, so the hub knows how old its list is.
    pub(crate) fn begin(&mut self) {
        self.commands = None;
    }

    pub(crate) async fn settings(&mut self, tools: &Tools, agent: AgentId, open: &Program) -> Result<()> {
        let now = (open.harness.clone(), open.session.settings());
        if self.settings.as_ref() == Some(&now) {
            return Ok(());
        }
        let (harness, settings) = now.clone();
        let data = serde_json::to_value(AgentSettings { agent, harness, settings })?;
        self.settings = Some(now);
        tools.buffer.add(Write::Event { kind: AGENT_SETTINGS, data }).await
    }

    pub(crate) async fn commands(&mut self, tools: &Tools, agent: AgentId, open: &Program) -> Result<()> {
        let Some(commands) = open.session.commands() else { return Ok(()) };
        let now = (open.harness.clone(), commands);
        if self.commands.as_ref() == Some(&now) {
            return Ok(());
        }
        let (harness, commands) = now.clone();
        let data = serde_json::to_value(AgentCommands { agent, harness, commands })?;
        self.commands = Some(now);
        tools.buffer.add(Write::Event { kind: AGENT_COMMANDS, data }).await
    }
}

pub(crate) async fn tell_title(tools: &Tools, agent: AgentId, title: String) -> Result<()> {
    let data = serde_json::to_value(AgentTitle { agent, title })?;
    tools.buffer.add(Write::Event { kind: AGENT_TITLE, data }).await
}

pub(crate) async fn tell_notice(tools: &Tools, turn: TurnId, open: &mut Program) -> Result<()> {
    let Some(text) = open.notice.take() else { return Ok(()) };
    let content = json!({ "text": text });
    let entry = TurnEntry { turn, id: EntryId::generate(), kind: ItemKind::Notice.as_str().into(), content };
    let data = serde_json::to_value(entry)?;
    tools.buffer.add(Write::Event { kind: TURN_ENTRY, data }).await
}
