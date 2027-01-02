//! Reads what the hub tells, from pieces that can end anywhere.

use huxflux_kernel::{Error, Result};
use serde_json::{Value, json};

use crate::viewer_localhost_model::News;

const LARGEST: usize = 1024 * 1024;

#[derive(Default)]
pub(crate) struct Reader(Vec<u8>);

impl Reader {
    /// A kind of news that this app doesn't know is left out.
    pub(crate) fn read(&mut self, piece: &[u8]) -> Result<Vec<News>> {
        self.0.extend_from_slice(piece);
        if self.0.len() > LARGEST {
            return Err(garbled());
        }
        let mut news = Vec::new();
        while let Some(end) = self.0.windows(2).position(|two| two == b"\n\n") {
            let block: Vec<_> = self.0.drain(..end + 2).collect();
            let block = String::from_utf8(block).map_err(|_| garbled())?;
            let field = |name: &str| block.lines().find_map(|line| line.strip_prefix(name)).map(str::trim);
            let (Some(kind), Some(data)) = (field("event:"), field("data:")) else { continue };
            if ["on", "ports", "off"].contains(&kind) {
                let data: Value = serde_json::from_str(data)?;
                news.push(serde_json::from_value(json!({ "type": kind, "data": data }))?);
            }
        }
        Ok(news)
    }
}

fn garbled() -> Error {
    Error::invalid("unclear_answer", "The hub's answer can't be read.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewer_localhost_model::OpenPort;

    const STREAM: &str = "event: on\ndata: {\"id\":\"lcl_1\",\"place\":null}\n\n:\n\nevent: later\ndata: 1\n\n\
                          event: ports\ndata: {\"ports\":[{\"port\":3000,\"process\":\"1-1\",\"name\":\"größer\",\
                          \"started_by\":\"agent\",\"reach\":\"closed\"}],\"problem\":null}\n\n\
                          event: off\ndata: {\"reason\":\"closed\"}\n\n";

    #[test]
    fn news_can_be_cut_anywhere() {
        let port = OpenPort { port: 3000, name: "größer".into(), reach: "closed".into() };
        let expected = [
            News::On { id: "lcl_1".into(), place: None },
            News::Ports { ports: vec![port], problem: None },
            News::Off { reason: "closed".into() },
        ];
        for length in 1..STREAM.len() {
            let mut reader = Reader::default();
            let pieces = STREAM.as_bytes().chunks(length);
            let news: Vec<_> = pieces.flat_map(|piece| reader.read(piece).unwrap()).collect();
            assert_eq!(news, expected, "in pieces of {length}");
        }
    }

    #[test]
    fn what_never_ends_is_not_kept() {
        let mut reader = Reader::default();
        assert!((0..20).any(|_| reader.read(&vec![b'x'; 100_000]).is_err()));
    }
}
