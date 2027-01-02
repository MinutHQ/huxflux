use huxflux_documents::{Document, Kind, Peer, Received};
use huxflux_kernel::Result;
use loro::{LoroDoc, LoroText, VersionVector};

pub(crate) const HUB: Peer = 1000;

pub(crate) fn document(source: &str) -> Document {
    Document::new(Kind::Markdown, source, HUB).unwrap()
}

/// What runs in an app, without its screen.
pub(crate) struct Editor {
    pub(crate) doc: LoroDoc,
    pub(crate) peer: Peer,
    /// What the hub has of this one's changes.
    sent: VersionVector,
}

impl Editor {
    pub(crate) fn open(document: &Document, peer: Peer) -> Self {
        let doc = LoroDoc::from_snapshot(&document.everything().unwrap()).unwrap();
        doc.set_peer_id(peer).unwrap();
        let sent = doc.oplog_vv();
        Self { doc, peer, sent }
    }

    pub(crate) fn text(&self) -> LoroText {
        self.doc.get_text("text")
    }

    pub(crate) fn types(&self, at: usize, words: &str) {
        self.text().insert(at, words).unwrap();
        self.doc.commit();
    }

    pub(crate) fn hears(&self, passed_on: &[u8]) {
        if !passed_on.is_empty() {
            self.doc.import(passed_on).unwrap();
        }
    }

    /// What it did since it last sent something. Others' changes came from the hub, so it has them.
    pub(crate) fn unsent(&self) -> String {
        let all = self.doc.oplog_vv();
        let mut from = all.clone();
        from.insert(self.peer, self.sent.get(&self.peer).copied().unwrap_or(0));
        let sent = self.doc.export_json_updates_without_peer_compression(&from, &all);
        serde_json::to_string(&sent.unwrap()).unwrap()
    }

    pub(crate) fn sends(&mut self, document: &mut Document) -> Result<Received> {
        let received = document.receive(&self.unsent(), self.peer)?;
        self.sent = self.doc.oplog_vv();
        Ok(received)
    }

    pub(crate) fn does_anything(&self, random: &mut fastrand::Rng) {
        let text = self.text();
        for _ in 0..random.usize(1..5) {
            let length = text.len_unicode();
            if length > 0 && random.u8(..3) == 0 {
                let at = random.usize(..length);
                text.delete(at, random.usize(1..=(length - at).min(5))).unwrap();
            } else {
                let words = ["a", "größer 🥾 ", "\n", "# ", "**x**"][random.usize(..5)];
                text.insert(random.usize(..=length), words).unwrap();
            }
            if random.bool() {
                self.doc.commit();
            }
        }
        self.doc.commit();
    }
}
