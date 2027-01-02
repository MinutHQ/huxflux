//! The connection to a browser that runs next to our limits, over a pipe that only this process has. It could open any
//! file of the user, so nothing but what is listed here ever goes through.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
};

use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{ChildStdin, ChildStdout},
    sync::{mpsc, oneshot},
};
use url::Url;

/// A picture of a large screen fits.
const LONGEST: u64 = 32 * 1024 * 1024;
const WAITING: usize = 64;

/// Everything that is used, and no more. Commands that name a file or a folder are missing on purpose.
const ALLOWED: [&str; 33] = [
    "Accessibility.getFullAXTree",
    "Browser.getVersion",
    "Browser.setDownloadBehavior",
    "DOM.enable",
    "DOM.resolveNode",
    "Emulation.setDeviceMetricsOverride",
    "Emulation.setFocusEmulationEnabled",
    "Input.dispatchKeyEvent",
    "Input.dispatchMouseEvent",
    "Input.dispatchTouchEvent",
    "Input.insertText",
    "Log.enable",
    "Page.bringToFront",
    "Page.captureScreenshot",
    "Page.createIsolatedWorld",
    "Page.enable",
    "Page.getNavigationHistory",
    "Page.handleJavaScriptDialog",
    "Page.navigate",
    "Page.navigateToHistoryEntry",
    "Page.reload",
    "Page.screencastFrameAck",
    "Page.setInterceptFileChooserDialog",
    "Page.startScreencast",
    "Page.stopScreencast",
    "Runtime.callFunctionOn",
    "Runtime.enable",
    "Runtime.runIfWaitingForDebugger",
    "Target.closeTarget",
    "Target.createTarget",
    "Target.getTargets",
    "Target.setAutoAttach",
    "WebAuthn.enable",
];

/// Why something wasn't done.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Fault {
    /// The browser still works, and says this.
    Said(String),
    /// It can't be used any more.
    Gone,
}

impl Fault {
    pub(crate) fn said(text: impl Into<String>) -> Self {
        Self::Said(text.into())
    }
}

/// What the browser tells by itself.
#[derive(Debug, Deserialize)]
pub(crate) struct Event {
    pub(crate) method: String,
    #[serde(default)]
    pub(crate) params: Value,
    /// The tab, or nothing if it is about the whole browser.
    #[serde(default, rename = "sessionId")]
    pub(crate) session: String,
}

#[derive(Deserialize)]
struct Answer {
    id: u64,
    #[serde(default)]
    result: Value,
    error: Option<Problem>,
}

#[derive(Deserialize)]
struct Problem {
    message: String,
}

type Waiting = HashMap<u64, oneshot::Sender<Result<Value, Fault>>>;

#[derive(Clone)]
pub(crate) struct Line {
    sender: mpsc::Sender<String>,
    waiting: Arc<Mutex<Waiting>>,
    last: Arc<AtomicU64>,
}

fn lock(waiting: &Mutex<Waiting>) -> MutexGuard<'_, Waiting> {
    waiting.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Addresses of pages. The browser opens everything else with the rights of the user.
pub(crate) fn is_page(address: &str) -> bool {
    address.parse::<Url>().is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
}

fn is_allowed(method: &str, params: &Value) -> bool {
    let text = |name: &str| params.get(name).and_then(Value::as_str).unwrap_or_default();
    ALLOWED.contains(&method)
        && match method {
            "Browser.setDownloadBehavior" => *params == json!({ "behavior": "deny" }),
            "Page.navigate" => is_page(text("url")),
            "Target.createTarget" => text("url") == "about:blank",
            _ => true,
        }
}

impl Line {
    /// The future writes what is sent, and closes the pipe when it is dropped. That ends the browser.
    pub(crate) fn new(mut pipe: ChildStdin) -> (Self, impl Future<Output = ()> + Send) {
        let (sender, mut messages) = mpsc::channel::<String>(WAITING);
        let writing = async move {
            while let Some(message) = messages.recv().await {
                if pipe.write_all(format!("{message}\0").as_bytes()).await.is_err() {
                    return;
                }
            }
        };
        (Self { sender, waiting: Arc::default(), last: Arc::default() }, writing)
    }

    /// Without a browser. Everything that is asked for works.
    #[cfg(test)]
    pub(crate) fn willing() -> Self {
        let (sender, mut messages) = mpsc::channel::<String>(WAITING);
        let waiting = Arc::<Mutex<Waiting>>::default();
        let asked = Arc::clone(&waiting);
        tokio::spawn(async move {
            while let Some(message) = messages.recv().await {
                let Answer { id, .. } = serde_json::from_str(&message).unwrap();
                lock(&asked).remove(&id).unwrap().send(Ok(Value::Null)).unwrap();
            }
        });
        Self { sender, waiting, last: Arc::default() }
    }

    /// `session` is the tab, or empty for the whole browser.
    pub(crate) async fn ask(&self, session: &str, method: &str, params: Value) -> Result<Value, Fault> {
        if !is_allowed(method, &params) {
            return Err(Fault::said("The browser may not do this."));
        }
        let id = self.last.fetch_add(1, Relaxed) + 1;
        let mut message = json!({ "id": id, "method": method, "params": params });
        if let (false, Some(message)) = (session.is_empty(), message.as_object_mut()) {
            message.insert("sessionId".into(), session.into());
        }
        let (told, answer) = oneshot::channel();
        lock(&self.waiting).insert(id, told);
        let _forget = Forget { waiting: &self.waiting, id };
        self.sender.send(message.to_string()).await.map_err(|_| Fault::Gone)?;
        answer.await.map_err(|_| Fault::Gone)?
    }

    /// Ends with the browser, or if it says something that is none of its language.
    pub(crate) async fn read(&self, pipe: ChildStdout, mut heard: impl FnMut(Event)) {
        let mut pipe = BufReader::new(pipe);
        loop {
            let mut message = Vec::new();
            let read = (&mut pipe).take(LONGEST).read_until(0, &mut message).await;
            if !read.is_ok_and(|length| length > 0) || message.pop() != Some(0) {
                break;
            }
            if let Ok(Answer { id, result, error }) = serde_json::from_slice(&message) {
                let answer = error.map_or(Ok(result), |problem| Err(Fault::Said(problem.message)));
                // Nobody waits any more if a command was given up.
                if let Some(told) = lock(&self.waiting).remove(&id) {
                    told.send(answer).ok();
                }
            } else if let Ok(event) = serde_json::from_slice(&message) {
                heard(event);
            } else {
                break;
            }
        }
        self.close();
    }

    /// Whoever still waits hears that it is gone.
    pub(crate) fn close(&self) {
        lock(&self.waiting).clear();
    }
}

struct Forget<'a> {
    waiting: &'a Mutex<Waiting>,
    id: u64,
}

impl Drop for Forget<'_> {
    fn drop(&mut self) {
        lock(self.waiting).remove(&self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_reaches_files_or_weakens_the_browser_is_refused() {
        for method in [
            "Browser.grantPermissions",
            "Browser.setPermission",
            "DOM.getFileInfo",
            "DOM.setFileInputFiles",
            "Extensions.loadUnpacked",
            "Fetch.fulfillRequest",
            "Input.dispatchDragEvent",
            "IO.read",
            "Network.loadNetworkResource",
            "Page.addScriptToEvaluateOnNewDocument",
            "Page.setBypassCSP",
            "Page.setDownloadBehavior",
            "Runtime.evaluate",
            "Security.setIgnoreCertificateErrors",
            "Storage.getCookies",
            "SystemInfo.getProcessInfo",
            "Target.attachToBrowserTarget",
            "Target.createBrowserContext",
            "Target.exposeDevToolsProtocol",
            "Tracing.start",
            "page.navigate",
        ] {
            assert!(!is_allowed(method, &json!({ "url": "https://a.dev" })), "{method}");
        }
    }

    #[test]
    fn allowed_commands_are_checked_for_what_they_name() {
        for address in [
            "file:///etc/passwd",
            "FILE:///etc/passwd",
            " file:///etc/passwd",
            "view-source:https://a.dev",
            "view-source:file:///etc/passwd",
            "chrome://settings",
            "devtools://devtools/bundled/inspector.html",
            "javascript:1",
            "data:text/html,x",
            "blob:https://a.dev/1",
            "about:blank",
            "filesystem:http://a.dev/x",
            "ftp://a.dev",
            "mailto:a@a.dev",
            "/etc/passwd",
            "",
        ] {
            assert!(!is_allowed("Page.navigate", &json!({ "url": address })), "{address}");
            assert!(
                address == "about:blank" || !is_allowed("Target.createTarget", &json!({ "url": address }))
            );
        }
        assert!(is_allowed("Page.navigate", &json!({ "url": "http://localhost:3000/" })));
        for behavior in [
            json!({ "behavior": "allow", "downloadPath": "/home" }),
            json!({ "behavior": "default" }),
            json!({ "behavior": "deny", "downloadPath": "/home" }),
        ] {
            assert!(!is_allowed("Browser.setDownloadBehavior", &behavior), "{behavior}");
        }
    }
}
