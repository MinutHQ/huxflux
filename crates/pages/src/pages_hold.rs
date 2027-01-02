//! The tabs of a browser next to our limits: how they begin, where our own functions run in them, and what the user
//! does there.

#![expect(
    clippy::indexing_slicing,
    reason = "a missing field of an answer is null, and only objects are changed"
)]

use std::{sync::Arc, time::Duration};

use futures_util::future::join_all;
use huxflux_protocol::ScreenInput;
use serde_json::{Value, json};
use tokio::{
    sync::watch,
    time::{sleep, timeout},
};

use crate::{
    pages_keys::edits,
    pages_line::{Fault, Line},
    pages_messages::messages,
    pages_tabs::{Dialog, Tab, Tabs, Todo},
};

const LOADING: Duration = Duration::from_secs(15);
/// Before this, a click that leads to another page hasn't begun to.
const STARTING: Duration = Duration::from_millis(150);
/// For one input of the user. A page that is busy gets the next one all the same.
const INPUT: Duration = Duration::from_secs(1);

#[derive(Clone)]
pub(crate) struct Acts {
    pub(crate) line: Line,
    pub(crate) tabs: Arc<watch::Sender<Tabs>>,
    pub(crate) size: Arc<watch::Sender<[u32; 2]>>,
}

impl Acts {
    pub(crate) fn new(line: Line) -> Self {
        let size = watch::Sender::new([1280, 800]);
        Self { line, tabs: Arc::new(watch::Sender::new(Tabs::default())), size: Arc::new(size) }
    }

    /// What an event asks for, except pictures.
    pub(crate) async fn do_for(&self, todo: Todo) {
        match todo {
            Todo::Prepare(session) => {
                if self.prepare(&session).await.is_err() {
                    let target = self.tabs.borrow().all.iter().find(|tab| tab.session == session).map(target);
                    self.close(target.unwrap_or_default()).await;
                }
            }
            Todo::Close(target) => self.close(target).await,
            Todo::Nothing | Todo::Picture { .. } => {}
        }
    }

    async fn close(&self, target: String) {
        self.line.ask("", "Target.closeTarget", json!({ "targetId": target })).await.ok();
    }

    /// Before the page in it does anything.
    async fn prepare(&self, session: &str) -> Result<(), Fault> {
        let size = *self.size.borrow();
        let steps = [
            ("Page.enable", json!({})),
            ("DOM.enable", json!({})),
            ("Runtime.enable", json!({})),
            ("Log.enable", json!({})),
            // No window asks for a file of the user.
            ("Page.setInterceptFileChooserDialog", json!({ "enabled": true })),
            // No window asks for a passkey or a finger of the user.
            ("WebAuthn.enable", json!({})),
            ("Emulation.setFocusEmulationEnabled", json!({ "enabled": true })),
            ("Emulation.setDeviceMetricsOverride", shape(size)),
            ("Runtime.runIfWaitingForDebugger", json!({})),
        ];
        let asked = steps.map(|(method, params)| self.line.ask(session, method, params));
        join_all(asked).await.into_iter().collect::<Result<Vec<_>, _>>()?;
        self.change(|tabs| tabs.of(session).map(|tab| tab.is_ready = true));
        Ok(())
    }

    pub(crate) fn change<T>(&self, change: impl FnOnce(&mut Tabs) -> T) -> Option<T> {
        let mut result = None;
        self.tabs.send_modify(|tabs| result = Some(change(tabs)));
        result
    }

    pub(crate) fn now(&self) -> String {
        self.tabs.borrow().now.clone()
    }

    pub(crate) async fn until(&self, fits: impl FnMut(&Tabs) -> bool) {
        // Fails only without a sender, and this has one.
        self.tabs.subscribe().wait_for(fits).await.ok();
    }

    /// To the tab that is used now.
    pub(crate) async fn send(&self, method: &str, params: Value) -> Result<Value, Fault> {
        self.line.ask(&self.now(), method, params).await
    }

    pub(crate) fn dialog(&self) -> Option<Dialog> {
        self.tabs.borrow().tab().and_then(|tab| tab.dialog.clone())
    }

    pub(crate) fn notes(&self) -> String {
        let notes = self.change(|tabs| tabs.tab_mut().map(|tab| std::mem::take(&mut tab.notes)));
        notes.flatten().unwrap_or_default().into_iter().collect::<Vec<_>>().join("\n")
    }

    pub(crate) async fn until_asked(&self) {
        self.until(|tabs| tabs.tab().is_some_and(|tab| tab.dialog.is_some())).await;
    }

    /// Something else starts to load soon after it was asked to, or not at all.
    pub(crate) async fn loaded(&self) {
        sleep(STARTING).await;
        timeout(LOADING, self.until(|tabs| !tabs.tab().is_some_and(|tab| tab.is_loading))).await.ok();
    }

    /// A new tab in place of all others, which takes their past with it.
    pub(crate) async fn renew(&self) -> Result<(), Fault> {
        let old: Vec<_> = self.tabs.borrow().all.iter().map(target).collect();
        self.change(Tabs::count_again);
        self.line.ask("", "Target.createTarget", json!({ "url": "about:blank" })).await?;
        for target in &old {
            self.close(target.clone()).await;
        }
        let is_new = |tab: &Tab| tab.is_ready && !old.contains(&tab.target);
        self.until(|tabs| tabs.all.len() == 1 && tabs.tab().is_some_and(is_new)).await;
        Ok(())
    }

    async fn world(&self) -> Result<i64, Fault> {
        let (session, known, frame) = {
            let tabs = self.tabs.borrow();
            let tab = tabs.tab().ok_or_else(|| Fault::said("The page closed itself."))?;
            (tab.session.clone(), tab.world, tab.target.clone())
        };
        if let Some(known) = known {
            return Ok(known);
        }
        let params = json!({ "frameId": frame, "worldName": "huxflux" });
        let made = self.line.ask(&session, "Page.createIsolatedWorld", params).await?;
        let world = made["executionContextId"].as_i64().ok_or_else(|| Fault::said("The page is gone."))?;
        self.change(|tabs| tabs.of(&session).map(|tab| tab.world = Some(world)));
        Ok(world)
    }

    pub(crate) async fn ask_page(&self, task: &str, values: &[&str]) -> Result<Value, Fault> {
        let world = self.world().await?;
        let done = self.call("executionContextId", world.into(), task, values).await;
        // The page can have changed in between. Then the next try gets a new world.
        if done.is_err() {
            self.change(|tabs| tabs.tab_mut().map(|tab| tab.world = None));
        }
        done
    }

    pub(crate) async fn call(
        &self,
        on: &str,
        which: Value,
        task: &str,
        values: &[&str],
    ) -> Result<Value, Fault> {
        let values: Vec<_> = values.iter().map(|value| json!({ "value": value })).collect();
        let params = json!({
            on: which, "functionDeclaration": task, "arguments": values, "returnByValue": true,
        });
        let mut called = self.send("Runtime.callFunctionOn", params).await?;
        if called["exceptionDetails"].is_object() {
            return Err(Fault::said("This can't be used like this."));
        }
        Ok(called["result"]["value"].take())
    }

    pub(crate) async fn ask_element(
        &self,
        number: &str,
        task: &str,
        values: &[&str],
    ) -> Result<Value, Fault> {
        let missing = || Fault::said(format!("There is no e{number} on the page now. Look again."));
        let at = number.parse::<usize>().ok().and_then(|number| number.checked_sub(1)).ok_or_else(missing)?;
        let element = self.tabs.borrow().tab().and_then(|tab| tab.elements.get(at).copied());
        let element = element.ok_or_else(missing)?;
        let params = json!({ "backendNodeId": element, "executionContextId": self.world().await? });
        let found = self.send("DOM.resolveNode", params).await.map_err(|_| missing())?;
        self.call("objectId", found["object"]["objectId"].clone(), task, values).await
    }

    /// What the user did with their mouse, finger or keyboard.
    pub(crate) async fn input(&self, input: &ScreenInput) -> Result<(), Fault> {
        for message in messages(input) {
            let Some((method, params)) = as_command(message) else { continue };
            tokio::select! {
                sent = timeout(INPUT, self.send(method, params)) => if sent == Ok(Err(Fault::Gone)) {
                    return Err(Fault::Gone);
                },
                () = self.until_asked() => {}
            }
        }
        Ok(())
    }
}

fn target(tab: &Tab) -> String {
    tab.target.clone()
}

pub(crate) fn shape([width, height]: [u32; 2]) -> Value {
    json!({ "width": width, "height": height, "deviceScaleFactor": 1, "mobile": false })
}

/// The other driver has the same words in them, and takes them as they are.
fn as_command(mut message: Value) -> Option<(&'static str, Value)> {
    let message = message.as_object_mut()?;
    let method = match message.remove("type")?.as_str()? {
        "input_mouse" => "Input.dispatchMouseEvent",
        "input_touch" => "Input.dispatchTouchEvent",
        "input_keyboard" => "Input.dispatchKeyEvent",
        _ => return None,
    };
    let kind = message.remove("eventType")?;
    let is_key = kind == "keyDown";
    message.insert("type".into(), kind);
    let mut params = Value::Object(std::mem::take(message));
    if is_key {
        params["commands"] = edits(&params).into();
    }
    Some((method, params))
}
