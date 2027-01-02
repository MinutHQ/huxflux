//! What JavaScript sees of `documents`. All rules are there, so a server in JavaScript merges exactly as the hub does.

use huxflux_documents::{Document, Kind, Peer};
use huxflux_kernel::{Error, Result};
use js_sys::{Reflect, Uint8Array};
use wasm_bindgen::prelude::*;

/// An `Error` with the field `code`.
fn thrown(error: &Error) -> JsValue {
    let shown = js_sys::Error::new(&error.to_string());
    Reflect::set(&shown, &"code".into(), &error.code().into()).ok();
    shown.into()
}

fn kind_of(name: &str) -> Result<Kind> {
    match name {
        "markdown" => Ok(Kind::Markdown),
        "html" => Ok(Kind::Html),
        _ => Err(Error::conflict("not_editable", "Only documents and pages can be edited so far.")),
    }
}

/// A number that JavaScript can't hold exactly, so it is text there.
fn peer(editor: &str) -> Result<Peer> {
    editor.parse().map_err(|_| Error::invalid("invalid_id", "An editor is a number."))
}

#[wasm_bindgen]
pub struct SharedDocument(Document);

#[wasm_bindgen]
impl SharedDocument {
    /// Starts with a file. `own` is for what is merged into it here.
    pub fn begin(kind: &str, source: &str, own: &str) -> Result<Self, JsValue> {
        let begin = || Document::new(kind_of(kind)?, source, peer(own)?);
        begin().map(Self).map_err(|error| thrown(&error))
    }

    /// As it was saved, with the changes since then. `own` must be another one than before.
    #[allow(clippy::needless_pass_by_value, reason = "JavaScript gives a list away")]
    pub fn open(kind: &str, saved: &[u8], changes: Vec<Uint8Array>, own: &str) -> Result<Self, JsValue> {
        let changes: Vec<Vec<u8>> = changes.iter().map(Uint8Array::to_vec).collect();
        let open = || Document::open(kind_of(kind)?, saved, &changes, peer(own)?);
        open().map(Self).map_err(|error| thrown(&error))
    }

    /// Takes what an editor sent. Returns what everybody else has to get, which is empty if it was known already.
    pub fn receive(&mut self, json: &str, editor: &str) -> Result<Vec<u8>, JsValue> {
        let received = peer(editor).and_then(|editor| self.0.receive(json, editor));
        received.map(|received| received.passed_on).map_err(|error| thrown(&error))
    }

    /// Adds what is different between two versions of the file. Returns what everybody has to get.
    pub fn merge(&mut self, base: &str, new: &str) -> Result<Vec<u8>, JsValue> {
        self.0.merge(base, new).map_err(|error| thrown(&error))
    }

    /// The content of the file.
    pub fn written(&self) -> Result<String, JsValue> {
        self.0.written().map_err(|error| thrown(&error))
    }

    /// For somebody who has nothing yet.
    pub fn everything(&self) -> Result<Vec<u8>, JsValue> {
        self.0.everything().map_err(|error| thrown(&error))
    }

    /// To save it. Nothing if it wouldn't open as the same document again. Then start a new one from the file.
    #[wasm_bindgen(js_name = toKeep)]
    pub fn to_keep(&self) -> Result<Option<Vec<u8>>, JsValue> {
        self.0.to_keep().map_err(|error| thrown(&error))
    }

    /// What somebody misses who has this version of it.
    pub fn since(&self, version: &[u8]) -> Result<Vec<u8>, JsValue> {
        self.0.since(version).map_err(|error| thrown(&error))
    }

    /// Where the newest change since this version is, as a cursor for the other editors.
    #[wasm_bindgen(js_name = placeSince)]
    pub fn place_since(&self, version: &[u8]) -> Result<Option<String>, JsValue> {
        self.0.place_since(version).map_err(|error| thrown(&error))
    }

    /// What it includes.
    pub fn version(&self) -> Vec<u8> {
        self.0.version()
    }

    /// Of the file, in bytes.
    pub fn size(&self) -> usize {
        self.0.size()
    }

    /// After that, throw it away and open it again from what was saved.
    #[wasm_bindgen(js_name = isHarmed)]
    pub fn is_harmed(&self) -> bool {
        self.0.is_harmed()
    }
}
