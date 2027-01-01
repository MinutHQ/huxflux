//! Gives an agent a browser on this machine, if the user turned it on. The hub has no part in what happens there.

use std::{path::PathBuf, sync::Arc};

use base64::{Engine, prelude::BASE64_STANDARD};
use huxflux_chrome::{Chrome, ChromePlace, Tab};
use huxflux_kernel::{Clock, CommandId, Error, Result, WorkspaceId};
use huxflux_live::Screens;
use huxflux_pages::{Driver, Pages, Part, Place, Way, clear_left};
use huxflux_protocol::{CHROME_CHANGED, RunsIn, StartTurn, WorkspaceBrowser};
use huxflux_sandbox::{Back, Rules};
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::{
    runner_buffer::{Buffer, Write},
    runner_commands::Tools,
    runner_limits::hub_of,
    runner_setup::Setup,
    runner_shots::Shots,
};

pub(crate) const BROWSER: &str = "browser";

/// On a Mac, a browser can't protect this computer inside of our limits.
const BESIDE: bool = cfg!(target_os = "macos");

/// What the user should know before an agent with limits gets one.
pub(crate) fn browser_warning() -> Option<String> {
    let text = "On a Mac, the browser of an agent is protected by Chrome alone. A harmful page that breaks out of \
                Chrome could open your files.";
    BESIDE.then(|| text.to_owned())
}

/// Where browsers that run next to our limits keep their profiles until they end. What an earlier run left, because it
/// was killed, is deleted.
pub(crate) fn profiles(setup: &Setup) -> PathBuf {
    let all = setup.home.join("browsers");
    let own = all.join(CommandId::generate().to_string());
    if BESIDE {
        let own = own.clone();
        tokio::spawn(async move { clear_left(&all, &own).await });
    }
    own
}

/// `None` if it is turned off. An error says why it doesn't work here.
pub(crate) async fn browser(tools: &Tools, start: &StartTurn) -> Result<Option<Browser>> {
    let kind = match start.limits.browser {
        huxflux_protocol::Browser::None => return Ok(None),
        huxflux_protocol::Browser::Own => Kind::Own(Arc::new(pages(tools, start).await?)),
        huxflux_protocol::Browser::Chrome => Kind::Chrome(Arc::new(tab(tools, start)?)),
    };
    Ok(Some(Browser { kind, shots: tools.shots.clone(), workspace: start.workspace }))
}

/// The hub never asks for it elsewhere, and this doesn't rely on that.
fn tab(tools: &Tools, start: &StartTurn) -> Result<Tab> {
    let limits = &start.limits;
    if tools.setup.sandbox.is_some() || limits.runs_in != RunsIn::Machine || limits.is_unlimited() {
        let why = "Only an agent with limited access on the user's own computer can use their Chrome.";
        return Err(Error::conflict("browser_unavailable", why));
    }
    Tab::new(tools.chrome()?.clone(), start.agent)
}

/// `None` if this can't be a computer with the user's Chrome.
pub(crate) fn chrome(setup: &Setup) -> Option<Chrome> {
    let hux = setup.hux.as_ref().filter(|_| setup.sandbox.is_none())?;
    let place = ChromePlace::of(&setup.home, &setup.user_home, &hux.program);
    let chrome = Chrome::new(place, Clock::default());
    let starting = chrome.clone();
    tokio::spawn(async move {
        if let Err(error) = starting.start().await {
            tracing::warn!(%error, "the user's Chrome can't connect");
        }
    });
    Some(chrome)
}

/// Tells the hub each time when the state of Chrome may be another one. Ends with the runner.
pub(crate) fn follow_chrome(chrome: &Chrome, buffer: Buffer) {
    let mut changes = chrome.changes();
    tokio::spawn(async move {
        while changes.changed().await.is_ok() {
            if buffer.add(Write::Event { kind: CHROME_CHANGED, data: json!({}) }).await.is_err() {
                return;
            }
        }
    });
}

async fn pages(tools: &Tools, start: &StartTurn) -> Result<Pages> {
    let limits = &start.limits;
    let setup = &tools.setup;
    let refused = |why: &str| Error::conflict("browser_unavailable", why);
    if setup.sandbox.is_some() {
        return Err(refused("A browser doesn't work in a sandbox yet, because it can't make its own there."));
    }
    let tool = setup.restricted.clone();
    let place = Place {
        tool: tool.ok_or_else(|| refused("This machine can't restrict what a browser reaches."))?,
        driver: setup.driver.clone().map_or_else(Driver::built_in, Ok)?,
        programs: setup.browser.clone(),
        path: setup.path.clone(),
        home: setup.user_home.clone(),
        scratch: if BESIDE { tools.profiles.clone() } else { setup.home.join("restricted") },
        idle: setup.idle,
        way: if BESIDE { Way::Beside { is_limited: !limits.is_unlimited() } } else { Way::Inside },
    };
    // Without the user's own network, whatever the agent has, because the pages are not the agent.
    let network = limits.network.clone();
    let rules = Rules { network, hub: hub_of(setup), ..Rules::default() };
    let session = tools.screens.open(start.workspace, "The agent has no page open.");
    let is_open = session.is_open();
    let pages = Pages::new(place, rules, session);
    pages.check().await?;
    tokio::spawn(tell(tools.buffer.clone(), tools.screens.clone(), start.workspace, is_open));
    Ok(pages)
}

/// Clients would have to ask all the time without it.
async fn tell(buffer: Buffer, screens: Screens, workspace: WorkspaceId, mut changes: watch::Receiver<bool>) {
    let mut is_there = true;
    while is_there {
        is_there = changes.changed().await.is_ok();
        // Another agent in the same workspace can have a newer one, which is what clients see.
        let is_open = screens.is_open(workspace);
        buffer.add(Write::Browser(WorkspaceBrowser { workspace, is_open })).await.ok();
    }
}

/// The browser of one agent, and how its pictures get to the hub.
#[derive(Clone)]
pub(crate) struct Browser {
    pub(crate) kind: Kind,
    pub(crate) shots: Shots,
    pub(crate) workspace: WorkspaceId,
}

#[derive(Clone)]
pub(crate) enum Kind {
    Own(Arc<Pages>),
    /// In the user's own.
    Chrome(Arc<Tab>),
}

impl Browser {
    /// For an agent that has its other tools in another way.
    pub(crate) const fn hint(&self) -> &'static str {
        match self.kind {
            Kind::Own(_) => {
                "(You have a browser to test web pages with. Run `hux browser` in your shell to see how.)"
            }
            Kind::Chrome(_) => {
                "(You can use the user's own Chrome. Run `hux browser` in your shell to see how.)"
            }
        }
    }

    /// The user's Chrome never reaches what the agent runs.
    pub(crate) fn lead_to(&self, back: &Back) {
        if let Kind::Own(pages) = &self.kind {
            pages.lead_to(back.clone());
        }
    }

    /// As the hub describes its tools.
    pub(crate) fn described(&self) -> Value {
        let description = match self.kind {
            Kind::Own(_) => "A browser to test web pages with. Run it alone to see its commands.",
            Kind::Chrome(_) => "A tab in the user's own Chrome. Run it alone to see its commands.",
        };
        json!({
            "name": BROWSER,
            "description": description,
            "inputSchema": {
                "type": "object",
                "properties": { "words": { "type": "array", "items": { "type": "string" } } },
            },
            "_meta": { "huxflux/words": "words" },
        })
    }
}

/// The result of a call, as the hub gives them.
pub(crate) enum Called {
    Answered(Value),
    /// The hub has to keep this PNG as an artifact.
    Shown {
        title: String,
        picture: Vec<u8>,
    },
}

pub(crate) fn wanted(arguments: Option<&Value>) -> Vec<String> {
    let words = arguments.and_then(|arguments| arguments.get("words")).and_then(Value::as_array);
    words.into_iter().flatten().filter_map(Value::as_str).map(Into::into).collect()
}

pub(crate) fn called(done: Result<Vec<Part>>) -> Called {
    let text = |text: &str| json!({ "type": "text", "text": text });
    let failed = |why: &str| Called::Answered(json!({ "content": [text(why)], "isError": true }));
    let parts = match done {
        Ok(parts) => parts,
        Err(error) => return failed(error.message()),
    };
    let mut content = Vec::new();
    for part in parts {
        content.push(match part {
            Part::Text(content) => text(&content),
            Part::Picture(data) => json!({ "type": "image", "data": data, "mimeType": "image/png" }),
            Part::Shown { title, picture } => {
                return match BASE64_STANDARD.decode(picture) {
                    Ok(picture) => Called::Shown { title, picture },
                    Err(_) => failed("The browser gave no picture."),
                };
            }
        });
    }
    Called::Answered(json!({ "content": content }))
}
