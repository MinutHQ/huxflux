//! Moves files between this machine and the hub. Large ones continue where they were when a connection breaks.

use std::{
    collections::BTreeMap,
    io::{self, SeekFrom},
    path::{Path, PathBuf},
    time::Duration,
};

use huxflux_harness::{AttachedFile, Message};
use huxflux_kernel::{CredentialId, Error, FileHash, FileHasher, Result, Token, TurnId, WorkspaceId};
use huxflux_protocol::{
    Attachment, CredentialHeader, FetchFile, Handover, Input, Limits, StartTurn, UsedCredential,
};
use huxflux_sandbox::Credential;
use reqwest::{
    Client, Method, RequestBuilder, Response, StatusCode,
    header::{CONTENT_RANGE, RANGE},
};
use serde::Deserialize;
use serde_json::json;
use tokio::{
    fs::{self, File},
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
    sync::watch,
    time::{sleep, timeout},
};

use crate::{runner_commands::Setup, runner_mentions::name_files};

const PATIENCE: Duration = Duration::from_mins(1);
/// Tries in a row that bring nothing. The pauses between them add up to about 15 seconds.
const TRIES: u32 = 6;
const FIRST_PAUSE: Duration = Duration::from_millis(250);
/// Small enough to arrive in time over a slow connection.
const PART: u64 = 1024 * 1024;

/// Where the hub keeps files, as this machine reaches it.
#[derive(Clone, Debug)]
pub struct FileServer {
    pub http: Client,
    /// Without a slash at the end.
    pub hub: String,
    /// This machine's own. It changes when the machine is paired again.
    pub token: watch::Receiver<Token>,
}

/// Files for the agents of one workspace. They are kept as long as the workspace.
pub(crate) fn files_folder(home: &Path, workspace: WorkspaceId) -> PathBuf {
    home.join("files").join(workspace.to_string())
}

/// Gets the files that came with a message.
pub(crate) async fn receive(
    setup: &Setup,
    workspace: WorkspaceId,
    folder: &Path,
    input: Input,
) -> Result<Message> {
    let text = name_files(input.text, folder, input.command).await?;
    let mut message = Message { text, command: input.command, ..Message::default() };
    if input.files.is_empty() {
        return Ok(message);
    }
    let folder = files_folder(&setup.home, workspace);
    fs::create_dir_all(&folder).await?;
    for file in input.files {
        let path = obtain(setup, &folder, &file).await?;
        message.files.push(AttachedFile { path, name: file.name, image_type: file.media_type });
    }
    Ok(message)
}

async fn obtain(setup: &Setup, folder: &Path, file: &Attachment) -> Result<PathBuf> {
    let path = folder.join(file.name_on_disk());
    // The agent may have changed its copy.
    if !is(&path, file.hash).await {
        server(setup)?.download(file, &path).await?;
    }
    Ok(path)
}

/// The message of a turn, after what the harness missed of the conversation.
pub(crate) async fn receive_first(setup: &Setup, start: &StartTurn) -> Result<Message> {
    let top = Path::new(&start.folder);
    let mut message = receive(setup, start.workspace, top, start.message.clone()).await?;
    if start.handover {
        let Handover { text, log, files } = server(setup)?.handover(start.turn).await?;
        let folder = files_folder(&setup.home, start.workspace);
        fs::create_dir_all(&folder).await?;
        for file in files {
            obtain(setup, &folder, &file).await?;
        }
        let path = folder.join(format!("conversation-{}.md", start.turn));
        fs::write(&path, log).await?;
        let text = name_files(text, top, false).await?;
        let path = path.display();
        message.before = format!(
            "Earlier in this conversation, with another agent. What its tools returned is in {path}, \
             next to all attached files.\n\n{text}"
        );
    }
    Ok(message)
}

/// Sends a file from the workspace, or one that the agent received. Links to anywhere else are refused.
pub(crate) async fn share(setup: &Setup, folder: &Path, wanted: &FetchFile) -> Result<Attachment> {
    let missing = || Error::not_found("file_missing", format!("There is no file {}.", wanted.path));
    let path = fs::canonicalize(folder.join(&wanted.path)).await.map_err(|_| missing())?;
    let name = path.file_name().ok_or_else(missing)?.to_string_lossy().into_owned();
    let allowed = [folder.to_owned(), files_folder(&setup.home, wanted.workspace)];
    let mut is_allowed = false;
    for folder in allowed {
        is_allowed |= fs::canonicalize(folder).await.is_ok_and(|folder| path.starts_with(folder));
    }
    if !is_allowed {
        let text = "Only files in the agent's workspace can be downloaded.";
        return Err(Error::denied("outside_workspace", text));
    }
    if !fs::metadata(&path).await?.is_file() {
        return Err(missing());
    }
    let (hash, size) = server(setup)?.upload(&mut File::open(&path).await?).await?;
    // The hub finds out the type itself.
    Ok(Attachment { hash, name, size, media_type: None })
}

/// The user's credentials that an agent uses. They are never saved here.
pub(crate) async fn credentials(setup: &Setup, used: &[UsedCredential]) -> Result<Vec<Credential>> {
    let mut credentials = Vec::new();
    for UsedCredential { id, hosts, variables, .. } in used {
        let CredentialHeader { name, value } = server(setup)?.credential(*id).await?;
        credentials.push(Credential::new(hosts.clone(), variables.clone(), &name, &value)?);
    }
    Ok(credentials)
}

/// The secrets that an agent's programs read, by the name of their variable. They are never saved here.
pub(crate) async fn readable(setup: &Setup, limits: &Limits) -> Result<BTreeMap<String, String>> {
    let mut variables = BTreeMap::new();
    for secret in &limits.readable {
        let CredentialHeader { name, value } = server(setup)?.credential(secret.id).await?;
        variables.insert(name, value);
    }
    Ok(variables)
}

pub(crate) fn server(setup: &Setup) -> Result<&FileServer> {
    let text = "This machine can't exchange files with the hub.";
    setup.files.as_ref().ok_or_else(|| Error::conflict("no_file_server", text))
}

async fn is(path: &Path, hash: FileHash) -> bool {
    let Ok(mut file) = File::open(path).await else { return false };
    measure(&mut file).await.is_ok_and(|(found, _)| found == hash)
}

/// From where it is now to its end.
async fn measure(file: &mut File) -> Result<(FileHash, u64)> {
    let (mut hasher, mut size) = (FileHasher::default(), 0);
    let mut buffer = vec![0; 256 * 1024];
    loop {
        let count = file.read(&mut buffer).await?;
        let Some(content) = buffer.get(..count).filter(|content| !content.is_empty()) else {
            return Ok((hasher.finish(), size));
        };
        hasher.update(content);
        size += count as u64;
    }
}

/// Why a step of a transfer failed.
enum Trouble {
    /// Trying again can help.
    ForNow(Error),
    Final(Error),
}

impl From<reqwest::Error> for Trouble {
    fn from(_: reqwest::Error) -> Self {
        Self::lost()
    }
}

impl Trouble {
    fn lost() -> Self {
        Self::ForNow(Error::conflict("transfer_failed", "The connection to the hub kept failing."))
    }
}

impl From<io::Error> for Trouble {
    fn from(error: io::Error) -> Self {
        Self::Final(error.into())
    }
}

#[derive(Default)]
struct Attempts {
    in_vain: u32,
    reached: u64,
}

impl Attempts {
    async fn again(&mut self, trouble: Trouble, reached: u64) -> Result<()> {
        let error = match trouble {
            Trouble::ForNow(error) => error,
            Trouble::Final(error) => return Err(error),
        };
        if reached > self.reached {
            *self = Self { in_vain: 0, reached };
        }
        if self.in_vain == TRIES {
            return Err(error);
        }
        sleep(FIRST_PAUSE * 2_u32.pow(self.in_vain)).await;
        self.in_vain += 1;
        Ok(())
    }
}

#[derive(Deserialize)]
struct Uploads {
    files: Vec<Upload>,
}

#[derive(Deserialize)]
struct Upload {
    received: u64,
    present: bool,
}

#[derive(Deserialize)]
struct Problem {
    error: Details,
}

#[derive(Deserialize)]
struct Details {
    message: String,
}

impl FileServer {
    async fn ask(
        &self,
        method: Method,
        path: &str,
        more: impl FnOnce(RequestBuilder) -> RequestBuilder + Send,
    ) -> Result<Response, Trouble> {
        let token = self.token.borrow().clone();
        let request = self.http.request(method, format!("{}/v1/{path}", self.hub));
        let request = more(request.bearer_auth(token.reveal()));
        let response = timeout(PATIENCE, request.send()).await.map_err(|_| Trouble::lost())??;
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let text = match response.json::<Problem>().await {
            Ok(problem) => problem.error.message,
            Err(_) => format!("The hub answered with {status}."),
        };
        let error = Error::conflict("file_refused", text);
        // With 409, the hub still works on a part whose answer was lost.
        let is_passing = matches!(status, StatusCode::CONFLICT | StatusCode::TOO_MANY_REQUESTS);
        Err(if status.is_server_error() || is_passing {
            Trouble::ForNow(error)
        } else {
            Trouble::Final(error)
        })
    }

    async fn handover(&self, turn: TurnId) -> Result<Handover> {
        let mut attempts = Attempts::default();
        loop {
            match self.try_handover(turn).await {
                Ok(handover) => return Ok(handover),
                Err(trouble) => attempts.again(trouble, 0).await?,
            }
        }
    }

    async fn try_handover(&self, turn: TurnId) -> Result<Handover, Trouble> {
        let answer = self.ask(Method::GET, &format!("turns/{turn}/handover"), |request| request).await?;
        Ok(answer.json().await?)
    }

    async fn credential(&self, id: CredentialId) -> Result<CredentialHeader> {
        let mut attempts = Attempts::default();
        loop {
            match self.try_credential(id).await {
                Ok(header) => return Ok(header),
                Err(trouble) => attempts.again(trouble, 0).await?,
            }
        }
    }

    async fn try_credential(&self, id: CredentialId) -> Result<CredentialHeader, Trouble> {
        let answer = self.ask(Method::GET, &format!("credentials/{id}/header"), |request| request).await?;
        Ok(answer.json().await?)
    }

    /// The file appears only when it is complete.
    pub(crate) async fn download(&self, file: &Attachment, to: &Path) -> Result<()> {
        let folder = to.parent().unwrap_or(to);
        let (content, part) = tempfile::Builder::new().prefix(".").tempfile_in(folder)?.into_parts();
        let (mut content, mut hasher, mut received) = (File::from_std(content), FileHasher::default(), 0);
        let mut attempts = Attempts::default();
        while received < file.size {
            if let Err(trouble) = self.continue_download(file, &mut content, &mut hasher, &mut received).await
            {
                attempts.again(trouble, received).await?;
            }
        }
        content.flush().await?;
        if hasher.finish() != file.hash {
            return Err(Error::conflict("file_damaged", format!("{} arrived damaged.", file.name)));
        }
        part.persist(to)?;
        Ok(())
    }

    async fn continue_download(
        &self,
        file: &Attachment,
        content: &mut File,
        hasher: &mut FileHasher,
        received: &mut u64,
    ) -> Result<(), Trouble> {
        let range = format!("bytes={received}-{}", file.size - 1);
        let path = format!("files/{}", file.hash);
        let mut response = self.ask(Method::GET, &path, |request| request.header(RANGE, range)).await?;
        if response.status() != StatusCode::PARTIAL_CONTENT {
            let text = "The hub did not send the part of the file that was asked for.";
            return Err(Trouble::Final(Error::conflict("file_damaged", text)));
        }
        while let Some(piece) = timeout(PATIENCE, response.chunk()).await.map_err(|_| Trouble::lost())?? {
            content.write_all(&piece).await?;
            hasher.update(&piece);
            *received += piece.len() as u64;
        }
        if *received < file.size { Err(Trouble::lost()) } else { Ok(()) }
    }

    /// The file has just been opened.
    pub(crate) async fn upload(&self, content: &mut File) -> Result<(FileHash, u64)> {
        let (hash, size) = measure(content).await?;
        let (mut sent, mut attempts) = (0, Attempts::default());
        while let Err(trouble) = self.continue_upload(content, hash, size, &mut sent).await {
            attempts.again(trouble, sent).await?;
        }
        Ok((hash, size))
    }

    async fn continue_upload(
        &self,
        content: &mut File,
        hash: FileHash,
        size: u64,
        sent: &mut u64,
    ) -> Result<(), Trouble> {
        let start = json!({ "files": [{ "hash": hash, "size": size }] });
        let answer = self.ask(Method::POST, "uploads", |request| request.json(&start)).await?;
        let known: Uploads = answer.json().await?;
        let mut upload = known.files.into_iter().next().ok_or_else(Trouble::lost)?;
        while !upload.present {
            let at = upload.received;
            content.seek(SeekFrom::Start(at)).await?;
            let mut part = Vec::new();
            (&mut *content).take(PART.min(size - at)).read_to_end(&mut part).await?;
            if part.is_empty() {
                let text = "The file became shorter while it was sent.";
                return Err(Trouble::Final(Error::conflict("file_changed", text)));
            }
            let range = format!("bytes {at}-{}/{size}", at + part.len() as u64 - 1);
            let path = format!("uploads/{hash}");
            let add = |request: RequestBuilder| request.header(CONTENT_RANGE, range).body(part);
            upload = self.ask(Method::PUT, &path, add).await?.json().await?;
            *sent = upload.received;
        }
        Ok(())
    }
}
