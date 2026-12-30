//! JSON-RPC 2.0 with one plugin: one message in each line. The hub asks and the plugin answers.

use std::{
    collections::HashMap,
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncRead, AsyncWrite, AsyncWriteExt},
    sync::{Notify, mpsc, oneshot},
    time::timeout,
};
use tokio_util::{
    codec::{FramedRead, LinesCodec, LinesCodecError},
    sync::CancellationToken,
};

/// The hub's API takes no more than this either.
const MAX_LINE: usize = 8 * 1024 * 1024;
/// Requests at the same time.
const MAX_WAITING: usize = 32;
/// Lines in a row that answer nothing, such as what a library prints.
const MAX_UNASKED: u32 = 1000;
/// Answers in a row that didn't come in time. Then it hangs.
const MAX_LATE: u32 = 3;
const UNKNOWN_METHOD: i64 = -32601;

/// Why a request has no result.
#[derive(Clone, Debug, PartialEq)]
pub enum Fault {
    /// The plugin's own answer.
    Refused { code: i64, message: String, data: Value },
    /// It doesn't run now, or has too much to do. Nothing was done.
    Away,
    /// It took too long or ended before it answered. It isn't known whether something was done.
    Lost,
}

impl Fault {
    /// For whoever asked.
    pub fn text(&self) -> String {
        match self {
            Self::Refused { message, .. } => message.clone(),
            Self::Away => "Not done: the plugin isn't running now. Try again later.".into(),
            Self::Lost => {
                "The plugin didn't answer. It isn't known whether this was done, so check before you try again."
                    .into()
            }
        }
    }
}

pub(crate) struct Connection {
    lines: mpsc::Sender<String>,
    asked: Mutex<Asked>,
    late: AtomicU32,
    hangs: Notify,
    closed: CancellationToken,
}

#[derive(Default)]
struct Asked {
    last: u64,
    waiting: HashMap<u64, oneshot::Sender<Result<Value, Fault>>>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<Value>,
    method: Option<String>,
    result: Option<Value>,
    error: Option<Refusal>,
}

#[derive(Deserialize)]
struct Refusal {
    #[serde(default)]
    code: i64,
    #[serde(default)]
    message: String,
    #[serde(default)]
    data: Value,
}

/// Takes the question back when nobody waits for its answer any more.
struct Question<'a> {
    connection: &'a Connection,
    id: u64,
}

impl Drop for Question<'_> {
    fn drop(&mut self) {
        self.connection.asked().waiting.remove(&self.id);
    }
}

impl Connection {
    /// `write` has to run for anything to be sent, and `read` for anything to be answered.
    pub(crate) fn new() -> (Self, mpsc::Receiver<String>) {
        let (lines, receiver) = mpsc::channel(MAX_WAITING);
        let (asked, late, hangs) = (Mutex::default(), AtomicU32::new(0), Notify::new());
        (Self { lines, asked, late, hangs, closed: CancellationToken::new() }, receiver)
    }

    fn asked(&self) -> MutexGuard<'_, Asked> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) async fn request(
        &self,
        method: &str,
        params: Value,
        patience: Duration,
    ) -> Result<Value, Fault> {
        let (sender, answer) = oneshot::channel();
        let question = {
            let mut asked = self.asked();
            if self.closed.is_cancelled() || asked.waiting.len() >= MAX_WAITING {
                return Err(Fault::Away);
            }
            asked.last += 1;
            let id = asked.last;
            asked.waiting.insert(id, sender);
            Question { connection: self, id }
        };
        let id = question.id;
        let line = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string();
        let asking = async {
            self.lines.send(line).await.map_err(|_| Fault::Away)?;
            answer.await.unwrap_or(Err(Fault::Lost))
        };
        if let Ok(result) = timeout(patience, asking).await {
            return result;
        }
        let cancel = json!({ "jsonrpc": "2.0", "method": "cancel", "params": { "id": id } });
        // If there is no room, the plugin doesn't read either.
        self.lines.try_send(cancel.to_string()).ok();
        if self.late.fetch_add(1, Ordering::Relaxed) + 1 >= MAX_LATE {
            self.hangs.notify_one();
        }
        Err(Fault::Lost)
    }

    /// Ends the plugin's input, which tells it to stop.
    pub(crate) fn close(&self) {
        self.closed.cancel();
    }

    pub(crate) async fn write(
        &self,
        mut lines: mpsc::Receiver<String>,
        mut input: impl AsyncWrite + Unpin,
    ) -> std::io::Result<()> {
        loop {
            let line = tokio::select! {
                () = self.closed.cancelled() => return Ok(()),
                line = lines.recv() => line,
            };
            let Some(line) = line else { return Ok(()) };
            input.write_all(format!("{line}\n").as_bytes()).await?;
            input.flush().await?;
        }
    }

    /// Returns why nothing more can come.
    pub(crate) async fn read(&self, output: impl AsyncRead + Unpin) -> String {
        let why = self.read_all(output).await;
        self.closed.cancel();
        // Whoever still waits is told that the answer is lost.
        self.asked().waiting.clear();
        why
    }

    async fn read_all(&self, output: impl AsyncRead + Unpin) -> String {
        let mut lines = FramedRead::new(output, LinesCodec::new_with_max_length(MAX_LINE));
        let mut unasked = 0;
        loop {
            let line = tokio::select! {
                () = self.hangs.notified() => return "It doesn't answer any more.".into(),
                line = lines.next() => line,
            };
            match line {
                None => return "It ended.".into(),
                Some(Err(LinesCodecError::MaxLineLengthExceeded)) => {
                    return "It sent too much at once.".into();
                }
                Some(Err(LinesCodecError::Io(error))) => {
                    return format!("Its output can't be read: {error}.");
                }
                Some(Ok(line)) if self.receive(&line) => {
                    unasked = 0;
                    self.late.store(0, Ordering::Relaxed);
                }
                Some(Ok(_)) => unasked += 1,
            }
            if unasked > MAX_UNASKED {
                return "It writes too much that isn't an answer. Only answers belong in its output.".into();
            }
        }
    }

    /// Whether this is the answer to something that was asked, and the first one.
    fn receive(&self, line: &str) -> bool {
        let Ok(message) = serde_json::from_str::<Message>(line) else { return false };
        if let (Some(id), Some(_)) = (&message.id, &message.method) {
            let error =
                json!({ "code": UNKNOWN_METHOD, "message": "Plugins can't ask the hub for anything yet." });
            let refusal = json!({ "jsonrpc": "2.0", "id": id, "error": error });
            self.lines.try_send(refusal.to_string()).ok();
            return false;
        }
        let Some(id) = message.id.as_ref().and_then(Value::as_u64) else { return false };
        let Some(sender) = self.asked().waiting.remove(&id) else { return false };
        let result = match message.error {
            Some(Refusal { code, message, data }) => Err(Fault::Refused { code, message, data }),
            None => Ok(message.result.unwrap_or_default()),
        };
        // Fails if whoever asked is gone.
        sender.send(result).ok();
        true
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tokio::{
        io::{AsyncBufReadExt, BufReader, DuplexStream, duplex, split},
        task::JoinHandle,
    };

    use super::*;

    const SOON: Duration = Duration::from_secs(20);

    struct Plugin {
        connection: Arc<Connection>,
        output: tokio::io::WriteHalf<DuplexStream>,
        input: tokio::io::Lines<BufReader<tokio::io::ReadHalf<DuplexStream>>>,
        reading: JoinHandle<String>,
    }

    fn plugin() -> Plugin {
        let (hub, plugin) = duplex(1024);
        let (output, input) = split(hub);
        let (connection, lines) = Connection::new();
        let connection = Arc::new(connection);
        let (writer, reader) = (Arc::clone(&connection), Arc::clone(&connection));
        tokio::spawn(async move { writer.write(lines, input).await });
        let reading = tokio::spawn(async move { reader.read(output).await });
        let (input, output) = split(plugin);
        Plugin { connection, output, input: BufReader::new(input).lines(), reading }
    }

    impl Plugin {
        fn ask(&self, method: &'static str) -> JoinHandle<Result<Value, Fault>> {
            let connection = Arc::clone(&self.connection);
            tokio::spawn(async move { connection.request(method, json!({}), SOON).await })
        }

        async fn hear(&mut self) -> Value {
            serde_json::from_str(&self.input.next_line().await.unwrap().unwrap()).unwrap()
        }

        async fn say(&mut self, line: &str) {
            // Fails once the hub has stopped listening.
            self.output.write_all(format!("{line}\n").as_bytes()).await.ok();
        }
    }

    #[tokio::test]
    async fn answers_find_their_questions_in_any_order() {
        let mut plugin = plugin();
        let first = plugin.ask("first");
        let one = plugin.hear().await;
        let second = plugin.ask("second");
        let two = plugin.hear().await;
        assert_eq!((&one["method"], &two["method"]), (&json!("first"), &json!("second")));
        plugin.say("printed by a library").await;
        plugin.say(&json!({ "id": 99, "result": "nobody asked" }).to_string()).await;
        plugin.say(&json!({ "id": two["id"], "result": 2 }).to_string()).await;
        plugin.say(&json!({ "id": two["id"], "result": "again" }).to_string()).await;
        plugin.say(&json!({ "id": one["id"], "error": { "code": 7, "message": "No." } }).to_string()).await;
        assert_eq!(second.await.unwrap(), Ok(json!(2)));
        let no = Fault::Refused { code: 7, message: "No.".into(), data: Value::Null };
        assert_eq!(first.await.unwrap(), Err(no));
    }

    #[tokio::test]
    async fn a_plugin_that_asks_the_hub_is_refused() {
        let mut plugin = plugin();
        plugin.say(&json!({ "id": 1, "method": "agents/start" }).to_string()).await;
        let refused = plugin.hear().await;
        assert_eq!((&refused["id"], &refused["error"]["code"]), (&json!(1), &json!(UNKNOWN_METHOD)));
    }

    #[tokio::test]
    async fn whoever_waits_is_told_when_it_ends() {
        let mut plugin = plugin();
        let asked = plugin.ask("work");
        plugin.hear().await;
        let Plugin { connection, output, input, reading } = plugin;
        drop((output, input));
        assert_eq!(asked.await.unwrap(), Err(Fault::Lost));
        assert_eq!(reading.await.unwrap(), "It ended.");
        assert_eq!(connection.request("more", json!({}), SOON).await, Err(Fault::Away));
    }

    #[tokio::test]
    async fn a_flood_ends_the_connection() {
        let mut lines = plugin();
        for _ in 0..=MAX_UNASKED {
            lines.say("noise").await;
        }
        assert!(lines.reading.await.unwrap().contains("too much that isn't an answer"));

        let mut long = plugin();
        long.say(&"x".repeat(MAX_LINE + 2)).await;
        assert_eq!(long.reading.await.unwrap(), "It sent too much at once.");
    }

    #[tokio::test]
    async fn one_that_hangs_is_noticed_and_does_not_fill_up() {
        let mut plugin = plugin();
        for turn in 1..=MAX_LATE {
            let late = plugin.connection.request("work", json!({}), Duration::from_millis(20)).await;
            assert_eq!(late, Err(Fault::Lost));
            assert_eq!(plugin.hear().await["id"], json!(turn));
            assert_eq!(plugin.hear().await["params"]["id"], json!(turn), "it is told to stop");
        }
        assert_eq!(plugin.connection.asked().waiting.len(), 0);
        assert_eq!(plugin.reading.await.unwrap(), "It doesn't answer any more.");
    }

    #[tokio::test]
    async fn one_that_is_slow_now_and_then_does_not_hang() {
        let mut plugin = plugin();
        for turn in (1..=2 * u64::from(MAX_LATE)).step_by(2) {
            let late = plugin.connection.request("slow", json!({}), Duration::from_millis(5)).await;
            assert_eq!(late, Err(Fault::Lost));
            let asked = plugin.ask("work");
            plugin.say(&json!({ "id": turn + 1, "result": "done" }).to_string()).await;
            assert_eq!(asked.await.unwrap(), Ok(json!("done")));
        }
        assert!(!plugin.reading.is_finished());
    }

    #[tokio::test]
    async fn too_many_questions_are_refused_at_once() {
        let mut plugin = plugin();
        let asked: Vec<_> = (0..MAX_WAITING).map(|_| plugin.ask("work")).collect();
        for _ in &asked {
            plugin.hear().await;
        }
        assert_eq!(plugin.connection.request("more", json!({}), SOON).await, Err(Fault::Away));
        asked.iter().for_each(JoinHandle::abort);
    }
}
