//! A terminal's output as a stream. The hub asks for the next piece only after the last one was taken, so a slow
//! client holds nothing up and fills no memory.

use std::{convert::Infallible, time::Duration};

use axum::response::sse::{Event as Frame, KeepAlive, KeepAliveStream, Sse};
use futures_util::{Stream, StreamExt, stream::unfold};
use huxflux_access::until_removed;
use huxflux_kernel::{MachineId, Result};
use huxflux_machines::Live;
use huxflux_protocol::{READ_TERMINAL, ReadTerminal, TerminalEnd, TerminalOutput, TerminalPlace};
use huxflux_web::{Sender, Web};
use serde::Serialize;
use utoipa::ToSchema;

use crate::workbench_place::PATIENCE;

/// How long the machine waits for something new before it answers without. Shorter than `PATIENCE`.
const WAIT: Duration = Duration::from_secs(20);

/// The data of `output` has the first two, and that of `ended` the last.
#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct TerminalNews {
    /// Where this begins, in bytes from the start of the terminal.
    from: u64,
    /// Any bytes, because output can be cut inside a letter.
    base64: String,
    /// Missing if it was ended from outside.
    exit: Option<i32>,
}

struct Reader {
    machine: (Live, MachineId),
    at: TerminalPlace,
    known: u64,
    ended: Option<TerminalEnd>,
    is_over: bool,
}

/// The first answer is waited for, so that a missing terminal or machine is a normal error.
pub(crate) async fn follow(
    web: Web,
    Sender(client): Sender,
    machine: (Live, MachineId),
    at: TerminalPlace,
    known: u64,
) -> Result<Sse<KeepAliveStream<impl Stream<Item = Result<Frame, Infallible>>>>> {
    let mut reader = Reader { machine, at, known, ended: None, is_over: false };
    let first = reader.ask(Duration::ZERO).await?;
    let first = reader.show(first);
    let rest = unfold(reader, async |mut reader| Some((reader.next().await?, reader)));
    let stop = async move {
        tokio::select! {
            () = web.stop.cancelled() => {}
            () = until_removed(&web.store, client) => {}
        }
    };
    let frames = futures_util::stream::iter(first).chain(rest).map(Ok).take_until(Box::pin(stop));
    Ok(Sse::new(frames).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}

impl Reader {
    async fn ask(&self, wait: Duration) -> Result<TerminalOutput> {
        let wait_ms = u64::try_from(wait.as_millis()).unwrap_or(0);
        let content = ReadTerminal { place: self.at, after: self.known, wait_ms };
        let (live, machine) = &self.machine;
        live.ask(*machine, READ_TERMINAL, &content, PATIENCE).await
    }

    /// `None` ends the stream. The client then connects again, and learns why if that fails.
    async fn next(&mut self) -> Option<Frame> {
        loop {
            if let Some(TerminalEnd { exit }) = self.ended.take() {
                self.is_over = true;
                return frame("ended", self.known, &serde_json::json!({ "exit": exit }));
            }
            if self.is_over {
                return None;
            }
            let output = self.ask(WAIT).await.ok()?;
            if let Some(frame) = self.show(output) {
                return Some(frame);
            }
        }
    }

    fn show(&mut self, TerminalOutput { from, base64, ended }: TerminalOutput) -> Option<Frame> {
        self.ended = ended;
        let is_new = !base64.is_empty() || from != self.known;
        self.known = from + size_of_base64(&base64);
        if !is_new {
            return None;
        }
        frame("output", self.known, &serde_json::json!({ "from": from, "base64": base64 }))
    }
}

fn frame(kind: &str, id: u64, data: &serde_json::Value) -> Option<Frame> {
    Frame::default().id(id.to_string()).event(kind).json_data(data).ok()
}

/// How many bytes it stands for.
fn size_of_base64(text: &str) -> u64 {
    let padding = text.bytes().rev().take_while(|byte| *byte == b'=').count();
    (text.len() / 4 * 3 - padding.min(text.len())) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_size_is_known_without_decoding() {
        for (text, size) in [("", 0), ("YQ==", 1), ("YWI=", 2), ("YWJj", 3), ("YWJjZA==", 4)] {
            assert_eq!(size_of_base64(text), size, "{text}");
        }
    }
}
