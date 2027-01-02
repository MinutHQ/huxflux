//! What an agent and the user can do with a browser next to our limits. Each is made of a few fixed commands, so
//! nobody outside of this process ever says what goes to the browser.

#![expect(
    clippy::indexing_slicing,
    reason = "a missing field of an answer is null, and only objects are changed"
)]

use std::time::Duration;

use huxflux_hux::Answered;
use serde_json::{Value, json};
use tokio::time::{Instant, sleep};

use crate::{
    pages_hold::{Acts, shape},
    pages_keys::{edits, key},
    pages_line::{Fault, is_page},
    pages_look::as_text,
    pages_tabs::Dialog,
};

const WAITING: Duration = Duration::from_secs(20);
const LOOKS_EVERY: Duration = Duration::from_millis(200);
const LONGEST_QUESTION: usize = 1000;

/// These run in a world of their own, so a page can't change what they do.
const TITLE: &str = "function () { return `${document.title}\\n${location.href}` }";
const SHOWS: &str = "function (text) { return Boolean(document.body?.innerText.includes(text)) }";
const SELECT: &str = "function () {
  this.focus()
  if (this.isContentEditable) this.ownerDocument.getSelection().selectAllChildren(this)
  else this.select()
}";
const CHOOSE: &str = "function (wanted) {
  const found = [...this.options].find((one) => one.value === wanted || one.label.trim() === wanted)
  if (!found) return false
  this.value = found.value
  for (const kind of ['input', 'change']) this.dispatchEvent(new Event(kind, { bubbles: true }))
  return true
}";
/// Nothing if something else is on top, such as a frame of another site.
const PLACE: &str = "function () {
  this.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' })
  const [box] = this.getClientRects()
  if (!box) return null
  const at = { x: box.left + box.width / 2, y: box.top + box.height / 2 }
  const hit = this.getRootNode().elementFromPoint(at.x, at.y)
  const isIt = hit && (this.contains(hit) || hit.contains(this) || this.labels?.[0]?.contains(hit))
  return isIt && !['IFRAME', 'FRAME', 'OBJECT', 'EMBED'].includes(hit.tagName) ? at : null
}";

fn done() -> String {
    "Done".into()
}

fn asking(Dialog { kind, message }: &Dialog) -> String {
    let message: String = message.chars().take(LONGEST_QUESTION).collect();
    format!("The page asks ({kind}): {message}\nAnswer with `hux browser accept` or `dismiss`.")
}

impl Acts {
    pub(crate) async fn run(&self, name: &str, values: &[String]) -> Result<Vec<Answered>, Fault> {
        let is_answer = ["accept", "answer", "dialog", "dismiss", "tab", "tabs"].contains(&name);
        let open = self.dialog();
        if let Some(dialog) = open.filter(|_| !is_answer) {
            return Err(Fault::Said(asking(&dialog)));
        }
        let text = tokio::select! {
            done = self.act(name, values) => done?,
            // A command that leads to a dialog only ends when somebody has answered it.
            () = self.until_asked(), if !is_answer => done(),
        };
        let said = |text| Answered { code: 0, text };
        Ok(match name {
            // As many as the other driver needs.
            "screenshot" => vec![said(String::new()), said(text)],
            "errors" => vec![said(text), said(String::new()), said(String::new())],
            "look" | "dialog" => vec![said(text)],
            _ => match (self.dialog(), self.notes()) {
                (Some(dialog), _) => vec![said(asking(&dialog))],
                (None, notes) if notes.is_empty() => vec![said(text)],
                (None, notes) => vec![said(format!("{text}\n{notes}"))],
            },
        })
    }

    async fn act(&self, name: &str, values: &[String]) -> Result<String, Fault> {
        if name != "open" && self.tabs.borrow().tab().is_none() {
            return Err(Fault::said("The page closed itself. Open one with `hux browser open <address>`."));
        }
        match (name, values) {
            ("open", [address]) => self.open(address).await,
            ("back", []) => self.back().await,
            ("reload", []) => self.and_load("Page.reload", json!({})).await,
            ("look", []) => self.look().await,
            ("click", [number]) => self.click(number).await,
            ("type", [number, text]) => self.fill(number, text).await,
            ("press", [name]) => self.press(name).await,
            ("choose", [number, option]) => self.choose(number, option).await,
            ("wait", [text]) => self.wait(text).await,
            ("accept", []) => self.answer(json!({ "accept": true })).await,
            ("answer", [text]) => self.answer(json!({ "accept": true, "promptText": text })).await,
            ("dismiss", []) => self.answer(json!({ "accept": false })).await,
            ("dialog", []) => Ok(self.asked().to_string()),
            ("tabs", []) => self.list().await,
            ("tab", [name]) => self.switch(name).await,
            ("size", [width, height]) => self.resize([width, height]).await,
            ("screenshot", _) => {
                let taken = self.send("Page.captureScreenshot", json!({ "format": "png" })).await?;
                Ok(taken["data"].as_str().unwrap_or_default().into())
            }
            ("errors", []) => {
                let all = self.change(|tabs| tabs.tab_mut().map(|tab| std::mem::take(&mut tab.messages)));
                Ok(all.flatten().unwrap_or_default().into_iter().collect::<Vec<_>>().join("\n"))
            }
            _ => Err(Fault::said(format!("This browser can't do `{name}`."))),
        }
    }

    async fn and_load(&self, method: &str, params: Value) -> Result<String, Fault> {
        self.send(method, params).await?;
        self.loaded().await;
        Ok(done())
    }

    pub(crate) async fn open(&self, address: &str) -> Result<String, Fault> {
        if self.tabs.borrow().tab().is_none() {
            self.line.ask("", "Target.createTarget", json!({ "url": "about:blank" })).await?;
        }
        self.until(|tabs| tabs.tab().is_some_and(|tab| tab.is_ready)).await;
        let opened = self.send("Page.navigate", json!({ "url": address })).await?;
        match opened["errorText"].as_str() {
            // The address leads to nothing that can be shown, such as a download.
            None | Some("" | "net::ERR_ABORTED") => {}
            Some(why) => return Err(Fault::said(format!("The page couldn't be opened: {why}."))),
        }
        self.loaded().await;
        self.title().await
    }

    async fn title(&self) -> Result<String, Fault> {
        Ok(self.ask_page(TITLE, &[]).await?.as_str().unwrap_or_default().into())
    }

    async fn back(&self) -> Result<String, Fault> {
        let history = self.send("Page.getNavigationHistory", json!({})).await?;
        let before = history["currentIndex"].as_u64().and_then(|at| usize::try_from(at).ok()?.checked_sub(1));
        let before = before.and_then(|at| history["entries"].get(at));
        let before = before.filter(|entry| entry["url"].as_str().is_some_and(is_page));
        let Some(before) = before else { return Err(Fault::said("There is no page before this one.")) };
        self.and_load("Page.navigateToHistoryEntry", json!({ "entryId": before["id"] })).await?;
        self.title().await
    }

    async fn look(&self) -> Result<String, Fault> {
        let session = self.now();
        let mut tree = self.line.ask(&session, "Accessibility.getFullAXTree", json!({})).await?;
        let (text, elements) = as_text(tree["nodes"].take());
        self.change(|tabs| tabs.of(&session).map(|tab| tab.elements = elements));
        Ok(text)
    }

    async fn click(&self, number: &str) -> Result<String, Fault> {
        let mut at = self.ask_element(number, PLACE, &[]).await?;
        if !at.is_object() {
            let text = format!("Something else covers e{number}, or it can't be seen. Look again.");
            return Err(Fault::Said(text));
        }
        for kind in ["mouseMoved", "mousePressed", "mouseReleased"] {
            at["type"] = kind.into();
            if kind != "mouseMoved" {
                (at["button"], at["clickCount"]) = ("left".into(), 1.into());
            }
            self.send("Input.dispatchMouseEvent", at.clone()).await?;
        }
        self.loaded().await;
        Ok(done())
    }

    async fn fill(&self, number: &str, text: &str) -> Result<String, Fault> {
        self.ask_element(number, SELECT, &[]).await?;
        self.strike("Delete").await?;
        self.send("Input.insertText", json!({ "text": text })).await?;
        Ok(done())
    }

    async fn press(&self, name: &str) -> Result<String, Fault> {
        self.strike(name).await?;
        self.loaded().await;
        Ok(done())
    }

    async fn strike(&self, name: &str) -> Result<(), Fault> {
        let mut pressed = key(name).ok_or_else(|| Fault::said(format!("{name} can't be pressed here.")))?;
        pressed["commands"] = edits(&pressed).into();
        pressed["type"] = if pressed["text"].is_string() { "keyDown" } else { "rawKeyDown" }.into();
        self.send("Input.dispatchKeyEvent", pressed.clone()).await?;
        pressed["type"] = "keyUp".into();
        if let Some(pressed) = pressed.as_object_mut() {
            pressed.retain(|name, _| !["commands", "text"].contains(&name.as_str()));
        }
        self.send("Input.dispatchKeyEvent", pressed).await.map(drop)
    }

    async fn choose(&self, number: &str, option: &str) -> Result<String, Fault> {
        if self.ask_element(number, CHOOSE, &[option]).await? != true {
            return Err(Fault::said(format!("There is no such option in e{number}.")));
        }
        self.loaded().await;
        Ok(done())
    }

    async fn wait(&self, text: &str) -> Result<String, Fault> {
        let end = Instant::now() + WAITING;
        while Instant::now() < end {
            match self.ask_page(SHOWS, &[text]).await {
                Ok(Value::Bool(true)) => return Ok(done()),
                Err(Fault::Gone) => return Err(Fault::Gone),
                _ => sleep(LOOKS_EVERY).await,
            }
        }
        Err(Fault::said("The page didn't show this within 20 seconds."))
    }

    async fn answer(&self, answer: Value) -> Result<String, Fault> {
        if self.dialog().is_none() {
            return Err(Fault::said("The page asks nothing now."));
        }
        self.send("Page.handleJavaScriptDialog", answer).await?;
        self.change(|tabs| tabs.tab_mut().map(|tab| tab.dialog = None));
        tokio::select! {
            () = self.loaded() => {}
            // The next one.
            () = self.until_asked() => {}
        }
        Ok(done())
    }

    /// As the other driver says it.
    fn asked(&self) -> Value {
        json!({ "data": match self.dialog() {
            Some(Dialog { kind, message }) => json!({ "hasDialog": true, "message": message, "type": kind }),
            None => json!({ "hasDialog": false }),
        } })
    }

    async fn list(&self) -> Result<String, Fault> {
        let found = self.line.ask("", "Target.getTargets", json!({})).await?;
        let tabs = self.tabs.borrow();
        let lines = tabs.all.iter().map(|tab| {
            let about = found["targetInfos"].as_array().into_iter().flatten();
            let about = about.clone().find(|one| one["targetId"] == tab.target.as_str());
            let text = |name: &str| about.and_then(|about| about[name].as_str()).unwrap_or_default();
            let mark = if tab.session == tabs.now { "*" } else { " " };
            format!("{mark} {}: {} {}", tab.name, text("title"), text("url"))
        });
        Ok(lines.collect::<Vec<_>>().join("\n"))
    }

    async fn switch(&self, name: &str) -> Result<String, Fault> {
        let found = self.tabs.borrow().all.iter().find(|tab| tab.name == name).map(|tab| tab.session.clone());
        let session = found.ok_or_else(|| Fault::said(format!("There is no tab {name}.")))?;
        self.line.ask(&session, "Page.bringToFront", json!({})).await?;
        self.change(|tabs| tabs.now = session);
        Ok(done())
    }

    async fn resize(&self, sides: [&str; 2]) -> Result<String, Fault> {
        let [width, height] = sides.map(|side| side.parse().unwrap_or(1000));
        self.size.send_replace([width, height]);
        self.send("Emulation.setDeviceMetricsOverride", shape([width, height])).await?;
        Ok(done())
    }
}
