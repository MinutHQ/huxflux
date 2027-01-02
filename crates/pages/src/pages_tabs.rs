//! What is known of the tabs of a browser next to our limits, from what it tells. Pure.

use std::collections::{BTreeSet, VecDeque};

use serde_json::Value;

use crate::{
    pages_line::{Event, is_page},
    pages_messages::short,
};

const MOST_MESSAGES: usize = 50;
const LONGEST_MESSAGE: usize = 500;
const MOST_TABS: usize = 20;

#[derive(Debug, Default)]
pub(crate) struct Tabs {
    pub(crate) all: Vec<Tab>,
    /// The session of the tab that commands are for.
    pub(crate) now: String,
    opened: usize,
    /// Why this browser has to end at once.
    pub(crate) wrong: Option<&'static str>,
}

#[derive(Debug, Default)]
pub(crate) struct Tab {
    /// As the agent calls it, such as `t1`.
    pub(crate) name: String,
    pub(crate) session: String,
    /// Also the name of its main frame.
    pub(crate) target: String,
    /// It can be used. Before, it waits.
    pub(crate) is_ready: bool,
    pub(crate) is_loading: bool,
    pub(crate) address: String,
    pub(crate) dialog: Option<Dialog>,
    /// From the numbers of `look`, less 1, to elements of this document.
    pub(crate) elements: Vec<i64>,
    /// Where our own functions run, out of reach of the page.
    pub(crate) world: Option<i64>,
    pub(crate) messages: VecDeque<String>,
    /// What the agent should know with the next answer.
    pub(crate) notes: BTreeSet<&'static str>,
}

/// What a page asks, until somebody answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Dialog {
    pub(crate) kind: String,
    pub(crate) message: String,
}

/// What somebody has to do about an event.
#[derive(Debug, PartialEq)]
pub(crate) enum Todo {
    Nothing,
    /// A new tab waits with this session. The page in it runs only when it is ready.
    Prepare(String),
    Close(String),
    Picture {
        session: String,
        picture: Value,
    },
}

/// Chrome itself keeps pages from opening files of this computer. If one does all the same, something is broken.
fn is_harmless(address: &str) -> bool {
    let inner = ["about:", "data:", "blob:http://", "blob:https://", "blob:null/", "chrome-error://"];
    address.is_empty() || is_page(address) || inner.iter().any(|start| address.starts_with(start))
}

impl Tabs {
    pub(crate) fn tab(&self) -> Option<&Tab> {
        self.all.iter().find(|tab| tab.session == self.now)
    }

    pub(crate) fn tab_mut(&mut self) -> Option<&mut Tab> {
        self.all.iter_mut().find(|tab| tab.session == self.now)
    }

    /// The next one is the first again.
    pub(crate) fn count_again(&mut self) {
        self.opened = 0;
    }

    pub(crate) fn of(&mut self, session: &str) -> Option<&mut Tab> {
        self.all.iter_mut().find(|tab| tab.session == session)
    }

    pub(crate) fn heard(&mut self, Event { method, mut params, session }: Event) -> Todo {
        let text = |path: &str| params.pointer(path).and_then(Value::as_str).unwrap_or_default().to_owned();
        match method.as_str() {
            "Target.attachedToTarget" => {
                return self.attached(text("/sessionId"), text("/targetInfo/targetId"));
            }
            "Target.detachedFromTarget" => {
                let gone = text("/sessionId");
                self.all.retain(|tab| tab.session != gone);
                if self.now == gone {
                    self.now = self.all.last().map(|tab| tab.session.clone()).unwrap_or_default();
                }
                return Todo::Nothing;
            }
            "Page.screencastFrame" => return Todo::Picture { session, picture: params.take() },
            "Inspector.targetCrashed" => self.wrong = Some("The page crashed, so the browser was closed."),
            _ => {}
        }
        if method == "Page.frameNavigated" && !is_harmless(&text("/frame/url")) {
            self.wrong = Some("The browser showed something that is no web page, so it was closed.");
        }
        if let Some(tab) = self.of(&session) {
            tab.heard(&method, &params);
        }
        Todo::Nothing
    }

    /// The newest one is used, as if somebody had clicked there.
    fn attached(&mut self, session: String, target: String) -> Todo {
        if self.all.len() >= MOST_TABS {
            return Todo::Close(target);
        }
        self.opened += 1;
        self.now.clone_from(&session);
        let name = format!("t{}", self.opened);
        self.all.push(Tab { name, session: session.clone(), target, ..Tab::default() });
        Todo::Prepare(session)
    }
}

impl Tab {
    fn heard(&mut self, method: &str, params: &Value) {
        let text = |path: &str| params.pointer(path).and_then(Value::as_str).unwrap_or_default();
        let is_main = text("/frameId") == self.target;
        match method {
            "Page.frameStartedLoading" if is_main => self.is_loading = true,
            "Page.frameStoppedLoading" if is_main => self.is_loading = false,
            "Page.navigatedWithinDocument" if is_main => self.address = short(text("/url")),
            "Page.frameNavigated" if text("/frame/id") == self.target => {
                self.address = short(&format!("{}{}", text("/frame/url"), text("/frame/urlFragment")));
                self.world = None;
                self.elements.clear();
            }
            "Page.javascriptDialogOpening" => {
                self.dialog = Some(Dialog { kind: text("/type").into(), message: text("/message").into() });
            }
            "Page.javascriptDialogClosed" => self.dialog = None,
            "Page.fileChooserOpened" => {
                _ = self.notes.insert("The page asks for a file, which doesn't work here.");
            }
            "Page.downloadWillBegin" => {
                _ = self.notes.insert("A download was stopped. They don't work here.");
            }
            "Runtime.consoleAPICalled" => {
                let all =
                    params.get("args").and_then(Value::as_array).into_iter().flatten().map(|argument| {
                        match argument.get("value") {
                            Some(Value::String(text)) => text.clone(),
                            Some(other) => other.to_string(),
                            None => {
                                let told = argument.get("description").and_then(Value::as_str);
                                told.unwrap_or_default().to_owned()
                            }
                        }
                    });
                self.keep(text("/type"), &all.collect::<Vec<_>>().join(" "));
            }
            "Runtime.exceptionThrown" => {
                let told = ["/exceptionDetails/exception/description", "/exceptionDetails/text"];
                let told = told.map(text).into_iter().find(|told| !told.is_empty());
                self.keep("error", told.unwrap_or_default());
            }
            "Log.entryAdded" => {
                let told = format!("{} {}", text("/entry/text"), text("/entry/url"));
                self.keep(text("/entry/level"), told.trim());
            }
            _ => {}
        }
    }

    fn keep(&mut self, kind: &str, text: &str) {
        let text: String = text.chars().take(LONGEST_MESSAGE).collect();
        self.messages.push_back(format!("[{kind}] {text}"));
        if self.messages.len() > MOST_MESSAGES {
            self.messages.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn event(session: &str, method: &str, params: Value) -> Event {
        Event { method: method.into(), params, session: session.into() }
    }

    fn with_tabs(count: usize) -> Tabs {
        let mut tabs = Tabs::default();
        for at in 1..=count {
            let params =
                json!({ "sessionId": format!("s{at}"), "targetInfo": { "targetId": format!("f{at}") } });
            assert_eq!(
                tabs.heard(event("", "Target.attachedToTarget", params)),
                Todo::Prepare(format!("s{at}"))
            );
        }
        tabs
    }

    #[test]
    fn the_newest_tab_is_used_and_after_it_the_one_before() {
        let mut tabs = with_tabs(3);
        assert_eq!(tabs.tab().unwrap().name, "t3");
        tabs.heard(event("", "Target.detachedFromTarget", json!({ "sessionId": "s1" })));
        assert_eq!(tabs.tab().unwrap().name, "t3");
        tabs.heard(event("", "Target.detachedFromTarget", json!({ "sessionId": "s3" })));
        assert_eq!(tabs.tab().unwrap().name, "t2");
        tabs.heard(event("", "Target.detachedFromTarget", json!({ "sessionId": "s2" })));
        assert!(tabs.tab().is_none());
        let mut full = with_tabs(MOST_TABS);
        let one_more = json!({ "sessionId": "x", "targetInfo": { "targetId": "y" } });
        assert_eq!(full.heard(event("", "Target.attachedToTarget", one_more)), Todo::Close("y".into()));
    }

    #[test]
    fn a_browser_that_shows_no_web_page_has_to_end() {
        for (frame, address, is_wrong) in [
            ("f1", "file:///etc/passwd", true),
            ("other", "file:///etc/passwd", true),
            ("f1", "chrome://settings/", true),
            ("f1", "view-source:https://a.dev/", true),
            ("other", "blob:file:///1", true),
            ("other", "devtools://devtools/x", true),
            ("f1", "filesystem:https://a.dev/x", true),
            ("f1", "https://a.dev/", false),
            ("other", "about:srcdoc", false),
            ("other", "blob:https://a.dev/1", false),
            ("f1", "chrome-error://chromewebdata/", false),
        ] {
            let mut tabs = with_tabs(1);
            tabs.heard(event(
                "s1",
                "Page.frameNavigated",
                json!({ "frame": { "id": frame, "url": address } }),
            ));
            assert_eq!(tabs.wrong.is_some(), is_wrong, "{address}");
        }
    }

    #[test]
    fn numbers_of_the_last_page_mean_nothing_on_the_next() {
        let mut tabs = with_tabs(1);
        let tab = tabs.tab_mut().unwrap();
        (tab.elements, tab.world) = (vec![7], Some(3));
        let frame = |id: &str| json!({ "frame": { "id": id, "url": "https://a.dev/", "urlFragment": "#x" } });
        tabs.heard(event("s1", "Page.frameNavigated", frame("inner")));
        assert_eq!(tabs.tab().unwrap().elements, [7]);
        tabs.heard(event("s1", "Page.frameNavigated", frame("f1")));
        let tab = tabs.tab().unwrap();
        assert!(tab.elements.is_empty() && tab.world.is_none() && tab.address == "https://a.dev/#x");
    }

    #[test]
    fn a_page_that_talks_all_the_time_does_not_fill_the_memory() {
        let mut tabs = with_tabs(1);
        for at in 0..200 {
            let args = json!([{ "value": at }, { "value": "x".repeat(9000) }, { "description": "Error" }]);
            tabs.heard(event("s1", "Runtime.consoleAPICalled", json!({ "type": "log", "args": args })));
        }
        let messages = &tabs.tab().unwrap().messages;
        assert_eq!(messages.len(), MOST_MESSAGES);
        assert!(messages[0].starts_with("[log] 150 xxx") && messages[0].len() < 600);
    }
}
