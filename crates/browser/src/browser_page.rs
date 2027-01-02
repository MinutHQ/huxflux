//! What JavaScript sees. Errors have a `code`, like those of the hub.

use std::{cell::RefCell, rc::Rc};

use bytes::Bytes;
use huxflux_kernel::{Error, Result};
use huxflux_tunnel::{Identity, Link};
use hyper::{
    HeaderMap,
    header::{HOST, HeaderName, HeaderValue},
};
use js_sys::{Function, Promise, Reflect, Uint8Array};
use tokio::sync::{Mutex, mpsc::Sender};
use wasm_bindgen::prelude::{JsValue, wasm_bindgen};
use wasm_bindgen_futures::{future_to_promise, spawn_local};

use crate::{
    browser_client::{Answer, Client},
    browser_wire::Wire,
};

type Thrown<T> = std::result::Result<T, JsValue>;

fn thrown(error: &Error) -> JsValue {
    let thrown = js_sys::Error::new(error.message());
    // Only fails for frozen objects.
    Reflect::set(&thrown, &"code".into(), &error.code().into()).ok();
    thrown.into()
}

fn invalid<E>(_: E) -> JsValue {
    thrown(&Error::invalid("invalid_request", "This request can't be sent."))
}

/// A new private key.
#[wasm_bindgen(js_name = newKey)]
pub fn new_key() -> Thrown<Vec<u8>> {
    Identity::generate().map_err(|error| thrown(&error))
}

#[wasm_bindgen(getter_with_clone)]
pub struct PairingLink {
    pub relay: String,
    pub hub: String,
    pub key: String,
    pub code: String,
}

#[wasm_bindgen(js_name = readLink)]
pub fn read_link(text: &str) -> Thrown<PairingLink> {
    let Link { relay, hub, key, code } = text.parse().map_err(|error| thrown(&error))?;
    Ok(PairingLink { relay: relay.into(), hub, key: key.to_string(), code })
}

#[wasm_bindgen]
pub struct Connection {
    wire: Wire,
    close: Function,
    client: Rc<Mutex<Option<Client>>>,
    upload: RefCell<Option<Sender<Bytes>>>,
}

#[wasm_bindgen]
impl Connection {
    /// `send` gets the bytes for the WebSocket. `close` is called when the connection has ended.
    #[wasm_bindgen(constructor)]
    pub fn new(send: Function, close: Function) -> Self {
        let wire = Wire::new(move |bytes| {
            // It throws only if the WebSocket is closed, which `end` says too.
            send.call1(&JsValue::NULL, &Uint8Array::from(bytes)).ok();
        });
        Self { wire, close, client: Rc::default(), upload: RefCell::default() }
    }

    pub fn receive(&self, bytes: Vec<u8>) {
        self.wire.receive(bytes.into());
    }

    pub fn end(&self) {
        self.wire.end();
    }

    /// Fails unless the other side is the hub with the key `hub`.
    pub async fn open(&self, private: Vec<u8>, hub: String) -> Thrown<()> {
        let opened = async {
            let own = Identity::new(&private)?;
            Client::open(self.wire.clone(), &own, hub.parse()?).await
        };
        let (client, work) = opened.await.map_err(|error: Error| thrown(&error))?;
        *self.client.lock().await = Some(client);
        let close = self.close.clone();
        spawn_local(async move {
            work.await;
            close.call0(&JsValue::NULL).ok();
        });
        Ok(())
    }

    /// `headers` has names and values in turn. If `has_content`, follow with `push` and `finish`.
    ///
    /// Not `async`, because then `push` could come before the start of the request.
    #[expect(clippy::needless_pass_by_value, reason = "JavaScript can only give it away")]
    #[wasm_bindgen(unchecked_return_type = "Promise<Answer>")]
    pub fn request(
        &self,
        method: &str,
        path: &str,
        headers: Vec<String>,
        has_content: bool,
    ) -> Thrown<Promise> {
        let (method, path) = (method.parse().map_err(invalid)?, path.parse().map_err(invalid)?);
        let headers = header_map(&headers)?;
        let mut client = self.client.try_lock().map_err(invalid)?;
        let (sender, answer) = client.as_mut().ok_or_else(|| invalid(()))?.request(method, path, headers);
        *self.upload.borrow_mut() = has_content.then_some(sender);
        Ok(future_to_promise(async {
            let answer = answer.await.map_err(|error| thrown(&error))?;
            Ok(PageAnswer { status: answer.status.as_u16(), answer: Mutex::new(answer) }.into())
        }))
    }

    /// Waits until it is on its way. False if the hub doesn't want any more of it.
    pub async fn push(&self, part: Vec<u8>) -> bool {
        let upload = self.upload.borrow().clone();
        match upload {
            Some(upload) => upload.send(part.into()).await.is_ok(),
            None => false,
        }
    }

    pub fn finish(&self) {
        self.upload.take();
    }

    /// Waits until the next request can be sent. False if that will never be.
    #[wasm_bindgen(js_name = isUsable)]
    pub async fn is_usable(&self) -> bool {
        match self.client.lock().await.as_mut() {
            Some(client) => client.is_usable().await,
            None => false,
        }
    }
}

fn header_map(fields: &[String]) -> Thrown<HeaderMap> {
    let mut headers = HeaderMap::from_iter([(HOST, HeaderValue::from_static("hub"))]);
    for [name, value] in fields.as_chunks().0 {
        headers.append(name.parse::<HeaderName>().map_err(invalid)?, value.parse().map_err(invalid)?);
    }
    Ok(headers)
}

#[wasm_bindgen(js_name = Answer)]
pub struct PageAnswer {
    #[wasm_bindgen(readonly)]
    pub status: u16,
    answer: Mutex<Answer>,
}

#[wasm_bindgen(js_class = Answer)]
impl PageAnswer {
    /// Names and values in turn.
    pub fn headers(&self) -> Vec<String> {
        let Ok(answer) = self.answer.try_lock() else { return Vec::new() };
        let text = |value: &HeaderValue| String::from_utf8_lossy(value.as_bytes()).into_owned();
        answer.headers.iter().flat_map(|(name, value)| [name.to_string(), text(value)]).collect()
    }

    /// The next part of the content, or nothing at its end.
    pub async fn next(&self) -> Thrown<Option<Uint8Array>> {
        let part: Result<_> = self.answer.lock().await.next().await;
        Ok(part.map_err(|error| thrown(&error))?.map(|part| Uint8Array::from(part.as_ref())))
    }
}
