//! Reads Server-Sent Events from pieces that can end anywhere.

use serde::Deserialize;
use serde_json::Value;

/// No event of a hub is close to this.
const LARGEST: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Event {
    pub(crate) seq: u64,
    pub(crate) topic: String,
    #[serde(rename = "type")]
    pub(crate) kind: String,
    pub(crate) data: Value,
}

#[derive(Debug)]
pub(crate) enum Heard {
    Event(Event),
    /// The hub can't say what was missed.
    Reset,
}

/// What came can't be understood, so something may be missing now.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Garbled;

/// Anything that a stream sends.
#[derive(Debug, Default)]
pub(crate) struct Frame {
    pub(crate) kind: String,
    pub(crate) data: String,
}

#[derive(Default)]
pub(crate) struct Reader {
    /// The rest of a line that isn't complete.
    rest: Vec<u8>,
    frame: Frame,
    is_idle: bool,
}

impl Frame {
    fn read(&self) -> Result<Heard, Garbled> {
        if self.kind == "reset" {
            return Ok(Heard::Reset);
        }
        serde_json::from_str(&self.data).map(Heard::Event).map_err(|_| Garbled)
    }
}

impl Reader {
    pub(crate) fn read(&mut self, piece: &[u8]) -> Result<Vec<Heard>, Garbled> {
        self.frames(piece)?.iter().map(Frame::read).collect()
    }

    pub(crate) fn frames(&mut self, piece: &[u8]) -> Result<Vec<Frame>, Garbled> {
        let mut heard = Vec::new();
        let mut pieces = piece.split(|byte| *byte == b'\n');
        let last = pieces.next_back().unwrap_or_default();
        for line in pieces {
            self.rest.extend_from_slice(line);
            let line = std::mem::take(&mut self.rest);
            heard.extend(self.line(std::str::from_utf8(&line).map_err(|_| Garbled)?));
        }
        self.rest.extend_from_slice(last);
        if self.rest.len() + self.frame.data.len() > LARGEST { Err(Garbled) } else { Ok(heard) }
    }

    /// Whether the hub had nothing more to say at some point since the last time. It sends an empty comment then.
    pub(crate) fn was_idle(&mut self) -> bool {
        std::mem::take(&mut self.is_idle)
    }

    fn line(&mut self, line: &str) -> Option<Frame> {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            return Some(std::mem::take(&mut self.frame)).filter(|frame| !frame.kind.is_empty());
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => value.clone_into(&mut self.frame.kind),
            "data" => self.frame.data.push_str(value),
            "" => self.is_idle = true,
            // `id` is in the data too.
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STREAM: &str = ": \n\nid: 7\nevent: entry.text\ndata: {\"seq\":7,\"topic\":\"agent:a\",\"type\":\"entry.text\",\
                          \"data\":{\"text\":\"größer 🥾\"}}\n\nevent: reset\ndata: {}\n\n";

    fn seen(heard: &[Heard]) -> Vec<String> {
        let name = |one: &Heard| match one {
            Heard::Event(event) => format!("{} {} {}", event.seq, event.topic, event.data),
            Heard::Reset => "reset".into(),
        };
        heard.iter().map(name).collect()
    }

    #[test]
    fn events_can_be_cut_anywhere() {
        let expected = ["7 agent:a {\"text\":\"größer 🥾\"}", "reset"];
        for length in 1..STREAM.len() {
            let mut reader = Reader::default();
            let heard: Vec<_> =
                STREAM.as_bytes().chunks(length).flat_map(|piece| reader.read(piece).unwrap()).collect();
            assert_eq!(seen(&heard), expected, "in pieces of {length}");
            assert!(reader.was_idle() && !reader.was_idle());
        }
        let windows = STREAM.replace('\n', "\r\n");
        assert_eq!(seen(&Reader::default().read(windows.as_bytes()).unwrap()), expected);
    }

    #[test]
    fn what_cannot_be_read_is_noticed() {
        for wrong in
            [&b"event: a\ndata: {\"seq\":\n\n"[..], b"event: a\ndata: []\n\n", b"event: a\ndata: \xff\n\n"]
        {
            assert_eq!(Reader::default().read(wrong).unwrap_err(), Garbled);
        }
        let mut endless = Reader::default();
        let piece = vec![b'x'; 1024 * 1024];
        assert!((0..20).any(|_| endless.read(&piece).is_err()), "it doesn't keep everything");
    }

    #[test]
    fn what_is_new_is_no_mistake() {
        let new = b"retry: 5\nsomething\nevent: new.kind\ndata: {\"seq\":1,\"topic\":\"new\",\"type\":\"new.kind\",\"data\":[1],\"more\":2}\n\n";
        assert_eq!(seen(&Reader::default().read(new).unwrap()), ["1 new [1]"]);
    }
}
