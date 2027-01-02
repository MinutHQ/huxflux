//! Answers what the hub asks while somebody waits for it.

use huxflux_kernel::{Error, Result, WorkspaceId};
use huxflux_protocol::{
    CHECK_FOLDER, CHROME_STATE, CLOSE_STREAM, CLOSE_TERMINAL, COLLECT_FILES, COMMIT_WORK, CONNECT_CHROME,
    CONNECT_SERVER, CollectFiles, FIND_FILES, FIND_IN_REPOSITORY, FIND_SERVER, FORGET_CHROME, FindFiles,
    LEAVE_SCREEN, LIST_CHATS, LIST_FOLDER, LIST_LINES, LIST_PROCESSES, LIST_TERMINALS, LOOK_FOR_PROCESSES,
    ListTerminals, LiveAnswer, LiveQuestion, OPEN_SIGN_IN, OPEN_TERMINAL, PUSH_WORK, PushedWork, READ_CHAT,
    READ_FILE, READ_STREAM, READ_TERMINAL, RESIZE_TERMINAL, ReadTerminal, ResizeTerminal, SAVE_WORK,
    SHOW_PLACE, SIGN_OUT, STOP_CHECKS, STOP_PROCESS, ServerStream, StillRunning, TAKE_SCREEN, TerminalPlace,
    UPDATE_MACHINE, UPDATE_WORK, USE_SCREEN, WATCH_SCREEN, WRITE_STREAM, WRITE_TERMINAL, WorkspacePath,
    WorkspacePlace, WriteTerminal,
};
use huxflux_vcs::Published;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::{
    runner_browse::{find, list, read},
    runner_collect::collect,
    runner_commands::{Runner, failure},
    runner_repositories::check_folder,
    runner_rescue::save_work,
    runner_servers::show_place,
    runner_shots::send,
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
                let FindFiles { workspace, search } = content(kind, data)?;
                let place = self.tools.open(workspace).await?;
                answer(
                    find(&self.workspaces.listings, place.system.as_ref(), &place.workspace, search).await?,
                )
            }
            FIND_IN_REPOSITORY => answer(self.workspaces.find_before(content(kind, data)?).await?),
            LIST_LINES => answer(self.workspaces.list_lines(content(kind, data)?).await?),
            LIST_CHATS => answer(self.chats.list(content(kind, data)?).await?),
            READ_CHAT => answer(self.chats.read(content(kind, data)?).await?),
            CHECK_FOLDER => answer(check_folder(content(kind, data)?).await?),
            COLLECT_FILES => {
                let wanted: CollectFiles = content(kind, data)?;
                if let Some(picture) = self.tools.shots.find(&wanted)? {
                    return answer(send(&self.tools.setup, picture).await?);
                }
                let top = self.folder(wanted.workspace).await?;
                answer(collect(&self.tools.setup, top, wanted).await?)
            }
            COMMIT_WORK => answer(self.workspaces.commit(content(kind, data)?).await?),
            STOP_CHECKS => {
                self.workspaces.stop_checks(content(kind, data)?);
                Ok(Value::Null)
            }
            PUSH_WORK => {
                let WorkspacePlace { workspace } = content(kind, data)?;
                let place = self.tools.open(workspace).await?;
                answer(pushed(place.system.publish(&place.workspace).await?)?)
            }
            UPDATE_WORK => answer(self.workspaces.update(content(kind, data)?).await?),
            SAVE_WORK => answer(save_work(&self.tools, content(kind, data)?).await?),
            OPEN_SIGN_IN => answer(terminals.open_sign_in(content(kind, data)?).await?),
            SIGN_OUT => answer(self.tools.sign_out(content(kind, data)?).await?),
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
            WATCH_SCREEN => answer(self.tools.screens.watch(content(kind, data)?).await?),
            TAKE_SCREEN => answer(self.tools.screens.take(content(kind, data)?)?),
            LEAVE_SCREEN => {
                self.tools.screens.leave(content(kind, data)?);
                Ok(Value::Null)
            }
            USE_SCREEN => answer(self.tools.screens.send(content(kind, data)?).await?),
            CHROME_STATE => answer(self.tools.chrome()?.state().await?),
            CONNECT_CHROME => answer(self.tools.chrome()?.connect().await?),
            FORGET_CHROME => answer(self.tools.chrome()?.forget().await?),
            _ => self.look_at_processes(kind, data).await,
        }
    }

    async fn look_at_processes(&self, kind: &str, data: Value) -> Result<Value> {
        let (processes, streams) = (&self.tools.processes, &self.tools.streams);
        match kind {
            LIST_PROCESSES => answer(processes.list(content(kind, data)?).await?),
            LOOK_FOR_PROCESSES => {
                let any = self.tools.remains.still_run(&self.terminals.waiting_shells().await).await?;
                answer(StillRunning { any })
            }
            STOP_PROCESS => answer(processes.stop(content(kind, data)?).await?),
            FIND_SERVER => answer(processes.find_server(content(kind, data)?).await?),
            CONNECT_SERVER => {
                let server = processes.connect(content(kind, data)?).await?;
                answer(streams.add(server)?)
            }
            UPDATE_MACHINE => answer(self.update(content(kind, data)?).await?),
            SHOW_PLACE => answer(show_place().await?),
            READ_STREAM => {
                let ServerStream { stream } = content(kind, data)?;
                answer(streams.read(stream).await?)
            }
            WRITE_STREAM => answer(streams.write(content(kind, data)?).await?),
            CLOSE_STREAM => {
                let ServerStream { stream } = content(kind, data)?;
                streams.close(stream);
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

fn pushed(Published { address, line, mut revisions }: Published) -> Result<PushedWork> {
    let (Some(line), Some(commit)) = (line, revisions.pop()) else {
        return Err(Error::conflict("nothing_to_push", "There was nothing to push."));
    };
    Ok(PushedWork { address, line, commit: commit.0 })
}

fn answer(value: impl Serialize) -> Result<Value> {
    Ok(serde_json::to_value(value)?)
}
