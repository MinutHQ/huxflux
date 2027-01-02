//! Connections that the hub opened to servers here, in pieces that it asks for.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use huxflux_kernel::{Error, ErrorKind, Result};
use huxflux_protocol::{LARGEST_PART, READ_WAIT_MS, ServerStream, StreamPart, WriteStream};
use huxflux_sandbox::Stream;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, ReadHalf, WriteHalf, split},
    sync::Mutex as Turn,
    time::timeout,
};
use tokio_util::sync::CancellationToken;

use crate::runner_commands::lock;

/// Each can have two questions open, and other questions need some room too.
const MOST: usize = 96;
const LARGEST_TEXT: usize = LARGEST_PART.div_ceil(3) * 4;

type Io = Box<dyn Stream>;

#[derive(Default)]
pub(crate) struct Streams(Mutex<All>);

#[derive(Default)]
struct All {
    open: HashMap<u64, Arc<Open>>,
    /// Never used again, so a late question can't reach another stream.
    newest: u64,
}

struct Open {
    from: Turn<ReadHalf<Io>>,
    to: Turn<WriteHalf<Io>>,
    closed: CancellationToken,
}

/// Closes all of them when it is dropped, because nobody can ask for them any more.
pub(crate) struct UntilDisconnected<'a>(&'a Streams);

impl Drop for UntilDisconnected<'_> {
    fn drop(&mut self) {
        for (_, open) in lock(&self.0.0).open.drain() {
            open.closed.cancel();
        }
    }
}

impl Streams {
    pub(crate) fn until_disconnected(&self) -> UntilDisconnected<'_> {
        UntilDisconnected(self)
    }

    pub(crate) fn add(&self, io: Io) -> Result<ServerStream> {
        let mut all = lock(&self.0);
        if all.open.len() >= MOST {
            let text = "Too many connections to servers are open on this machine.";
            return Err(Error::new(ErrorKind::Limited, "too_many_streams", text));
        }
        let (from, to) = split(io);
        all.newest += 1;
        let stream = all.newest;
        let open = Open { from: Turn::new(from), to: Turn::new(to), closed: CancellationToken::new() };
        all.open.insert(stream, Arc::new(open));
        Ok(ServerStream { stream })
    }

    pub(crate) async fn read(&self, stream: u64) -> Result<StreamPart> {
        let open = self.find(stream)?;
        let mut from = open.from.lock().await;
        let mut buffer = vec![0; LARGEST_PART];
        let reading = timeout(Duration::from_millis(READ_WAIT_MS), from.read(&mut buffer));
        let read = open.closed.run_until_cancelled(reading).await.ok_or_else(gone)?;
        let (length, end) = match read {
            Ok(Ok(length)) => (length, length == 0),
            // For whoever reads, a server that crashed has ended.
            Ok(Err(_)) => (0, true),
            Err(_) => (0, false),
        };
        Ok(StreamPart { base64: STANDARD.encode(buffer.get(..length).unwrap_or_default()), end })
    }

    pub(crate) async fn write(&self, WriteStream { stream, base64, end }: WriteStream) -> Result<()> {
        let open = self.find(stream)?;
        let invalid = || Error::invalid("invalid_input", "This isn't a part of a stream.");
        if base64.len() > LARGEST_TEXT {
            return Err(invalid());
        }
        let bytes = STANDARD.decode(base64).map_err(|_| invalid())?;
        let mut to = open.to.lock().await;
        let writing = async {
            to.write_all(&bytes).await?;
            if end { to.shutdown().await } else { to.flush().await }
        };
        open.closed.run_until_cancelled(writing).await.ok_or_else(gone)?.map_err(|_| gone())
    }

    pub(crate) fn close(&self, stream: u64) {
        if let Some(open) = lock(&self.0).open.remove(&stream) {
            open.closed.cancel();
        }
    }

    fn find(&self, stream: u64) -> Result<Arc<Open>> {
        lock(&self.0).open.get(&stream).cloned().ok_or_else(gone)
    }
}

fn gone() -> Error {
    Error::not_found("stream_closed", "This connection is closed.")
}

#[cfg(test)]
mod tests {
    use tokio::io::{DuplexStream, duplex};

    use super::*;

    fn text(part: &StreamPart) -> String {
        String::from_utf8(STANDARD.decode(&part.base64).unwrap()).unwrap()
    }

    fn open(streams: &Streams) -> (u64, DuplexStream) {
        let (near, far) = duplex(1024);
        (streams.add(Box::new(near)).unwrap().stream, far)
    }

    #[tokio::test(start_paused = true)]
    async fn both_directions_work_at_once_until_the_server_ends() {
        let streams = Streams::default();
        let (stream, mut far) = open(&streams);
        let write =
            |text: &str| streams.write(WriteStream { stream, base64: STANDARD.encode(text), end: false });
        // The one that reads waits, and doesn't stop the other.
        let (read, ()) = tokio::join!(streams.read(stream), async {
            write("ping").await.unwrap();
            let mut heard = [0; 4];
            far.read_exact(&mut heard).await.unwrap();
            assert_eq!(&heard, b"ping");
            far.write_all(b"pong").await.unwrap();
        });
        assert_eq!(text(&read.unwrap()), "pong");
        let quiet = streams.read(stream).await.unwrap();
        assert_eq!(
            (text(&quiet), quiet.end),
            (String::new(), false),
            "it says so instead of waiting forever"
        );
        drop(far);
        assert!(streams.read(stream).await.unwrap().end);
        assert_eq!(write("late").await.unwrap_err().code(), "stream_closed");
    }

    #[tokio::test]
    async fn a_server_can_answer_after_it_has_heard_everything() {
        let streams = Streams::default();
        let (stream, mut far) = open(&streams);
        let server = async {
            let mut heard = String::new();
            far.read_to_string(&mut heard).await.unwrap();
            far.write_all(heard.to_uppercase().as_bytes()).await.unwrap();
        };
        let client = async {
            let last = WriteStream { stream, base64: STANDARD.encode("all"), end: true };
            streams.write(last).await.unwrap();
            streams.read(stream).await.unwrap()
        };
        let (answer, ()) = tokio::join!(client, server);
        assert_eq!((text(&answer), answer.end), ("ALL".into(), false));
    }

    #[tokio::test]
    async fn what_is_closed_ends_for_everybody_who_waits() {
        let streams = Streams::default();
        let (first, mut far) = open(&streams);
        let (second, mut other) = open(&streams);
        let (read, ()) = tokio::join!(biased; streams.read(first), async { streams.close(first) });
        assert_eq!(read.unwrap_err().code(), "stream_closed");
        assert_eq!(far.read(&mut [0]).await.unwrap(), 0, "the server sees it too");
        assert_eq!(streams.read(first).await.unwrap_err().code(), "stream_closed");

        let (third, _far) = {
            let _connected = streams.until_disconnected();
            open(&streams)
        };
        for stream in [second, third] {
            assert_eq!(streams.read(stream).await.unwrap_err().code(), "stream_closed");
        }
        assert_eq!(other.read(&mut [0]).await.unwrap(), 0);
        assert!(open(&streams).0 > third, "a number is never used again");
    }

    #[tokio::test]
    async fn there_is_a_most_and_parts_have_a_size() {
        let streams = Streams::default();
        let all: Vec<_> = (0..MOST).map(|_| open(&streams)).collect();
        let (near, _far) = duplex(1);
        assert_eq!(streams.add(Box::new(near)).unwrap_err().code(), "too_many_streams");
        for base64 in ["?".to_owned(), "A".repeat(LARGEST_TEXT + 4)] {
            let refused =
                streams.write(WriteStream { stream: all[0].0, base64, end: false }).await.unwrap_err();
            assert_eq!(refused.code(), "invalid_input");
        }
    }
}
