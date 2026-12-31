//! Gives an agent a browser on this machine, if the user turned it on. The hub has no part in what happens there.

use std::sync::Arc;

use base64::{Engine, prelude::BASE64_STANDARD};
use huxflux_kernel::{Error, Result, WorkspaceId};
use huxflux_live::Screens;
use huxflux_pages::{Driver, Pages, Part, Place};
use huxflux_protocol::{Isolation, Network, StartTurn, WorkspaceBrowser};
use huxflux_sandbox::Rules;
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::{
    runner_buffer::{Buffer, Write},
    runner_commands::Tools,
    runner_limits::hub_of,
    runner_shots::Shots,
};

pub(crate) const BROWSER: &str = "browser";

/// `None` if it is turned off. An error says why it doesn't work here.
pub(crate) async fn pages(tools: &Tools, start: &StartTurn) -> Result<Option<Pages>> {
    let limits = &start.limits;
    if !limits.browser {
        return Ok(None);
    }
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
        scratch: setup.home.join("restricted"),
        idle: setup.idle,
    };
    let network = match limits.isolation {
        // Still without the user's own network, because the pages are not the agent.
        Isolation::AsYou => Network::Everything,
        _ => limits.network.clone(),
    };
    let rules = Rules { network, hub: hub_of(setup), ..Rules::default() };
    let session = tools.screens.open(start.workspace, "The agent has no page open.");
    let is_open = session.is_open();
    let pages = Pages::new(place, rules, session);
    pages.check().await?;
    tokio::spawn(tell(tools.buffer.clone(), tools.screens.clone(), start.workspace, is_open));
    Ok(Some(pages))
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
    pub(crate) pages: Arc<Pages>,
    pub(crate) shots: Shots,
    pub(crate) workspace: WorkspaceId,
}

/// As the hub describes its tools.
pub(crate) fn described() -> Value {
    json!({
        "name": BROWSER,
        "description": "A browser to test web pages with. Run it alone to see its commands.",
        "inputSchema": {
            "type": "object",
            "properties": { "words": { "type": "array", "items": { "type": "string" } } },
        },
        "_meta": { "huxflux/words": "words" },
    })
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

pub(crate) async fn called(pages: &Pages, arguments: Option<&Value>) -> Called {
    let words = arguments.and_then(|arguments| arguments.get("words")).and_then(Value::as_array);
    let words = words.into_iter().flatten().filter_map(Value::as_str).map(Into::into);
    let text = |text: &str| json!({ "type": "text", "text": text });
    let failed = |why: &str| Called::Answered(json!({ "content": [text(why)], "isError": true }));
    let parts = match pages.call(&words.collect::<Vec<_>>()).await {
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
