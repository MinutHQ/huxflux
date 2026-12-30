//! Answers what the hub asks while somebody waits for it.

use huxflux_kernel::{Error, Result, WorkspaceId};
use huxflux_protocol::{
    CLOSE_TERMINAL, FIND_FILES, FindFiles, LIST_FOLDER, LIST_TERMINALS, ListTerminals, LiveAnswer,
    LiveQuestion, OPEN_TERMINAL, READ_FILE, READ_TERMINAL, RESIZE_TERMINAL, ReadTerminal, ResizeTerminal,
    TerminalPlace, WRITE_TERMINAL, WorkspacePath, WriteTerminal,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::{
    runner_browse::{find, list, read},
    runner_commands::{Runner, failure},
    runner_terminal::Job,
};

/// Most of them only wait for something new in a terminal.
pub(crate) const QUESTIONS_AT_ONCE: usize = 256;

impl Runner {
    pub(crate) async fn answer(self, LiveQuestion { id, kind, data }: LiveQuestion) -> LiveAnswer {
        match self.look(&kind, data).await {
            Ok(data) => LiveAnswer { id, data, failure: None },
            Err(error) => LiveAnswer { id, data: Value::Null, failure: Some(failure(&error)) },
        }
    }

    async fn look(&self, kind: &str, data: Value) -> Result<Value> {
        let terminals = &self.terminals;
        match kind {
            LIST_FOLDER => {
                let WorkspacePath { workspace, path } = content(kind, data)?;
                answer(list(&self.folder(workspace).await?, &path).await?)
            }
            READ_FILE => {
                let WorkspacePath { workspace, path } = content(kind, data)?;
                answer(read(&self.folder(workspace).await?, &path).await?)
            }
            FIND_FILES => {
                let FindFiles { workspace, text, limit } = content(kind, data)?;
                let place = self.tools.open(workspace).await?;
                answer(find(place.system.as_ref(), &place.workspace, &text, limit).await?)
            }
            OPEN_TERMINAL => answer(terminals.open(content(kind, data)?).await?),
            LIST_TERMINALS => {
                let ListTerminals { workspace } = content(kind, data)?;
                answer(terminals.list(workspace))
            }
            READ_TERMINAL => {
                let ReadTerminal { place, after, wait_ms } = content(kind, data)?;
                answer(terminals.read(place, after, wait_ms).await?)
            }
            WRITE_TERMINAL => {
                let WriteTerminal { place, text } = content(kind, data)?;
                answer(terminals.pass(place, Job::Text(text)).await?)
            }
            RESIZE_TERMINAL => {
                let ResizeTerminal { place, size } = content(kind, data)?;
                answer(terminals.pass(place, Job::Size(size)).await?)
            }
            CLOSE_TERMINAL => {
                let place: TerminalPlace = content(kind, data)?;
                terminals.close(place);
                Ok(Value::Null)
            }
            _ => {
                let text = format!("This runner is too old for \"{kind}\". Update it.");
                Err(Error::invalid("unknown_question", text))
            }
        }
    }

    async fn folder(&self, workspace: WorkspaceId) -> Result<std::path::PathBuf> {
        Ok(self.tools.open(workspace).await?.workspace.folder)
    }
}

fn content<T: DeserializeOwned>(kind: &str, data: Value) -> Result<T> {
    serde_json::from_value(data)
        .map_err(|error| Error::invalid("invalid_question", format!("{kind}: {error}")))
}

fn answer(value: impl Serialize) -> Result<Value> {
    Ok(serde_json::to_value(value)?)
}
