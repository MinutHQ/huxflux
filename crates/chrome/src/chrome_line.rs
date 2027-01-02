//! The connection with the extension: one Chrome at a time, and only one that the user connected.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    time::Duration,
};

use huxflux_hux::CHROME_SOCKET;
use huxflux_kernel::{Clock, Error, Result};
use huxflux_protocol::{ChromeCode, ChromeState};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{
    fs,
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    sync::{mpsc, oneshot, watch},
    task::{JoinHandle, JoinSet},
    time::{sleep, timeout},
};

use crate::{
    chrome_files::{announce, extension, prepare, save_key, saved_key, withdraw},
    chrome_greeting::{Code, Hello, is_extension, number, our_proof},
};

const AT_ONCE: usize = 16;
const QUEUE: usize = 256;
/// A picture of a large page fits.
const LONGEST: u64 = 64 * 1024 * 1024;
/// Chrome takes no message over 1 MB, and a letter can take six bytes in it.
const LONGEST_TO_CHROME: usize = 1_000_000;

#[derive(Clone, Debug)]
pub struct ChromePlace {
    /// Of the runner, for what belongs to this.
    pub folder: PathBuf,
    /// The user's own home folder, where Chrome keeps its data.
    pub user_home: PathBuf,
    /// The program `hux`.
    pub program: PathBuf,
}

/// The user's Chrome on this machine. Copies are the same one.
#[derive(Clone)]
pub struct Chrome(Arc<Inner>);

struct Inner {
    place: ChromePlace,
    clock: Clock,
    state: Mutex<State>,
    files: tokio::sync::Mutex<Files>,
    changed: watch::Sender<()>,
}

#[derive(Default)]
struct State {
    key: Option<String>,
    code: Option<Code>,
    link: Option<Link>,
    newest: u64,
}

#[derive(Default)]
struct Files {
    is_loaded: bool,
    server: Option<JoinHandle<()>>,
}

impl Drop for Files {
    fn drop(&mut self) {
        if let Some(server) = &self.server {
            server.abort();
        }
    }
}

/// An extension that has proved itself.
struct Link {
    number: u64,
    out: mpsc::Sender<Value>,
    waiting: HashMap<u64, oneshot::Sender<Done>>,
}

/// What the extension answers to a command.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Done {
    id: u64,
    pub(crate) text: Option<String>,
    pub(crate) picture: Option<String>,
    pub(crate) error: Option<Problem>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Problem {
    pub(crate) code: String,
    pub(crate) message: String,
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn now_ms(&self) -> i64 {
        self.clock.now_ms()
    }
}

impl Chrome {
    pub fn new(place: ChromePlace, clock: Clock) -> Self {
        let (state, files) = (Mutex::default(), tokio::sync::Mutex::default());
        Self(Arc::new(Inner { place, clock, state, files, changed: watch::Sender::default() }))
    }

    /// Tells each time when the state may be another one.
    pub fn changes(&self) -> watch::Receiver<()> {
        self.0.changed.subscribe()
    }

    /// From then on the user's Chrome can connect, if the user allowed it before. Otherwise this does nothing.
    pub async fn start(&self) -> Result<()> {
        let mut files = self.0.files.lock().await;
        if files.is_loaded {
            return Ok(());
        }
        let key = saved_key(&self.0.place).await?;
        if key.is_some() {
            self.0.state().key = key;
            self.listen(&mut files).await?;
        }
        files.is_loaded = true;
        Ok(())
    }

    async fn listen(&self, files: &mut Files) -> Result<()> {
        // Also if it runs already, so that the extension is the one of this version.
        prepare(&self.0.place).await?;
        if files.server.is_none() {
            let socket = self.0.place.folder.join(CHROME_SOCKET);
            // Of a runner that has ended, because only one can use this folder.
            fs::remove_file(&socket).await.ok();
            files.server = Some(tokio::spawn(bind(&socket, Arc::downgrade(&self.0))?));
        }
        Ok(())
    }

    pub async fn state(&self) -> Result<ChromeState> {
        self.start().await?;
        let state = self.0.state();
        Ok(match (&state.link, &state.key) {
            (Some(_), _) => ChromeState::Connected,
            (None, Some(_)) => ChromeState::Closed,
            (None, None) => ChromeState::NotSetUp,
        })
    }

    /// Lets the user connect their Chrome. One that is connected already stays until the code was used.
    pub async fn connect(&self) -> Result<ChromeCode> {
        self.start().await?;
        let mut files = self.0.files.lock().await;
        announce(&self.0.place).await?;
        self.listen(&mut files).await?;
        let code = Code::generate(self.0.now_ms())?;
        let extension = extension(&self.0.place).to_string_lossy().into_owned();
        let shown = ChromeCode { code: code.shown(), expires_at_ms: code.expires_at_ms, extension };
        self.0.state().code = Some(code);
        Ok(shown)
    }

    /// Ends the connection, and no Chrome can connect again without a new code.
    pub async fn forget(&self) -> Result<()> {
        self.start().await?;
        let _files = self.0.files.lock().await;
        {
            let mut state = self.0.state();
            (state.key, state.code, state.link) = (None, None, None);
        }
        save_key(&self.0.place, None).await?;
        self.0.changed.send_replace(());
        Ok(withdraw(&self.0.place).await?)
    }

    /// Waits for the answer of the extension, which is an error if the tab or Chrome goes away meanwhile.
    pub(crate) async fn ask(&self, mut message: Value, patience: Duration) -> Result<Done> {
        let (reply, answer) = oneshot::channel();
        let (id, out) = {
            let mut state = self.0.state();
            state.newest += 1;
            let id = state.newest;
            let link = state.link.as_mut().ok_or_else(not_open)?;
            if let Some(fields) = message.as_object_mut() {
                fields.insert("id".into(), id.into());
            }
            if message.to_string().len() > LONGEST_TO_CHROME {
                return Err(Error::invalid("too_large", "This is too long for one command."));
            }
            link.waiting.insert(id, reply);
            (id, link.out.clone())
        };
        let asked = async {
            out.send(message).await.map_err(|_| not_open())?;
            answer.await.map_err(|_| not_open())
        };
        timeout(patience, asked).await.unwrap_or_else(|_| {
            if let Some(link) = &mut self.0.state().link {
                link.waiting.remove(&id);
            }
            Err(Error::conflict(
                "browser_too_slow",
                "Chrome didn't answer. Look at the page before you go on.",
            ))
        })
    }

    /// For what needs no answer.
    pub(crate) fn tell(&self, message: Value) {
        if let Some(link) = &self.0.state().link {
            // If it doesn't even take messages any more, its tabs end with the connection.
            link.out.try_send(message).ok();
        }
    }
}

fn not_open() -> Error {
    let why =
        "The user's Chrome isn't open, or Huxflux isn't connected with it. Only the user can change that.";
    Error::conflict("chrome_not_open", why)
}

#[cfg(not(unix))]
fn bind(_: &Path, _: Weak<Inner>) -> Result<impl Future<Output = ()>> {
    Err::<std::future::Ready<()>, _>(Error::conflict("chrome_missing", "This system isn't supported yet."))
}

#[cfg(unix)]
fn bind(socket: &Path, chrome: Weak<Inner>) -> Result<impl Future<Output = ()> + use<>> {
    Ok(serve(tokio::net::UnixListener::bind(socket)?, chrome))
}

#[cfg(unix)]
async fn serve(listener: tokio::net::UnixListener, chrome: Weak<Inner>) {
    let mut open = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept(), if open.len() < AT_ONCE => match accepted {
                Ok((stream, _)) => {
                    let (input, output) = stream.into_split();
                    _ = open.spawn(attend(input, output, chrome.clone()));
                }
                // Such as too many open files, which can pass.
                Err(_) => sleep(Duration::from_millis(100)).await,
            },
            Some(_) = open.join_next() => {}
        }
    }
}

/// From the first word to the end of one connection. Nothing is said about why it ends, because the extension shows
/// what the user can do.
#[cfg_attr(not(unix), expect(dead_code, reason = "nothing can connect there"))]
async fn attend(input: impl AsyncRead + Unpin, mut output: impl AsyncWrite + Unpin, chrome: Weak<Inner>) {
    let mut input = BufReader::new(input);
    let Some((number, outgoing)) = greet(&mut input, &mut output, &chrome).await else {
        // It stays open, or the extension would try the same again at once.
        while next(&mut input).await.is_some() {}
        return;
    };
    tokio::select! {
        () = send_all(outgoing, &mut output) => {}
        () = hear_all(&mut input, &chrome, number) => {}
    }
    if let Some(chrome) = chrome.upgrade() {
        // Another one may have taken its place.
        if chrome.state().link.take_if(|link| link.number == number).is_some() {
            chrome.changed.send_replace(());
        }
    }
}

async fn greet(
    input: &mut BufReader<impl AsyncRead + Unpin>,
    output: &mut (impl AsyncWrite + Unpin),
    chrome: &Weak<Inner>,
) -> Option<(u64, mpsc::Receiver<Value>)> {
    let ours = number().ok()?;
    send(output, &json!({ "type": "hello", "nonce": ours })).await?;
    let hello: Hello = serde_json::from_slice(&next(input).await?).ok()?;
    let chrome = chrome.upgrade()?;
    let Some(answer) = admit(&chrome, &ours, &hello).await else {
        send(output, &json!({ "type": "refused" })).await?;
        return None;
    };
    send(output, &answer).await?;
    let (out, outgoing) = mpsc::channel(QUEUE);
    let mut state = chrome.state();
    // It can have been taken back while the answer was on its way.
    state.key.as_ref()?;
    state.newest += 1;
    let number = state.newest;
    state.link = Some(Link { number, out, waiting: HashMap::new() });
    chrome.changed.send_replace(());
    Some((number, outgoing))
}

/// Our own proof, if the extension knows the key, or the code that the user typed.
async fn admit(chrome: &Inner, ours: &str, hello: &Hello) -> Option<Value> {
    let _files = chrome.files.lock().await;
    let now = chrome.now_ms();
    let secret = {
        let mut state = chrome.state();
        if hello.pairs { state.code.as_mut()?.take(now).map(Into::into) } else { state.key.clone() }
    }?;
    if !is_extension(&secret, ours, hello) {
        return None;
    }
    let proof = our_proof(&secret, ours, hello);
    if !hello.pairs {
        return Some(json!({ "type": "proof", "proof": proof }));
    }
    let key = number().ok()?;
    save_key(&chrome.place, Some(&key)).await.ok()?;
    let mut state = chrome.state();
    (state.key, state.code) = (Some(key.clone()), None);
    Some(json!({ "type": "proof", "proof": proof, "key": key }))
}

async fn send_all(mut outgoing: mpsc::Receiver<Value>, output: &mut (impl AsyncWrite + Unpin)) {
    while let Some(message) = outgoing.recv().await {
        if send(output, &message).await.is_none() {
            return;
        }
    }
}

async fn hear_all(input: &mut BufReader<impl AsyncRead + Unpin>, chrome: &Weak<Inner>, number: u64) {
    while let Some(line) = next(input).await {
        let (Ok(done), Some(chrome)) = (serde_json::from_slice::<Done>(&line), chrome.upgrade()) else {
            return;
        };
        let mut state = chrome.state();
        let Some(link) = state.link.as_mut().filter(|link| link.number == number) else { return };
        if let Some(reply) = link.waiting.remove(&done.id) {
            // Fails if nobody waits for it any more.
            reply.send(done).ok();
        }
    }
}

async fn send(output: &mut (impl AsyncWrite + Unpin), message: &Value) -> Option<()> {
    output.write_all(format!("{message}\n").as_bytes()).await.ok()
}

async fn next(input: &mut BufReader<impl AsyncRead + Unpin>) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    input.take(LONGEST).read_until(b'\n', &mut line).await.ok()?;
    line.ends_with(b"\n").then_some(line)
}

impl ChromePlace {
    /// As a runner with this folder has it.
    pub fn of(runner: &Path, user_home: &Path, program: &Path) -> Self {
        let (folder, user_home) = (runner.join("chrome"), user_home.to_owned());
        Self { folder, user_home, program: program.to_owned() }
    }
}
