//! Shows a browser next to our limits to whoever watches, and passes on what the user does there.

use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{
    sync::{mpsc, watch},
    time::{Instant, sleep, sleep_until},
};

use crate::{
    pages_hold::Acts,
    pages_line::Fault,
    pages_messages::{Size, picture},
    pages_tabs::Tabs,
    pages_user::Steps,
};

/// At most 10 pictures a second, because the next one only comes after the last was confirmed.
const BETWEEN: Duration = Duration::from_millis(100);
const PAUSE: Duration = Duration::from_secs(1);

/// What the browser sends. It can't send the next one before this was confirmed.
pub(crate) struct Taken {
    pub(crate) session: String,
    pub(crate) picture: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Frame {
    data: String,
    metadata: Size,
    session_id: u64,
}

/// Never ends by itself. The browser takes pictures only while somebody watches.
pub(crate) async fn show(steps: Steps, acts: Acts, mut taken: mpsc::Receiver<Taken>) {
    let session = &steps.session;
    loop {
        session.until_watched().await;
        let mut tabs = acts.tabs.subscribe();
        tabs.mark_changed();
        let mut shown = Shown::default();
        let ended = pass_on(&steps, &acts, &mut taken, &mut tabs, &mut shown).await;
        acts.line.ask(&shown.tab, "Page.stopScreencast", json!({})).await.ok();
        if ended.is_err() {
            return;
        }
        sleep(PAUSE).await;
    }
}

#[derive(Default)]
struct Shown {
    tab: String,
    address: String,
    /// What to confirm, and when.
    last: Option<(Instant, String, u64)>,
}

async fn pass_on(
    steps: &Steps,
    acts: &Acts,
    taken: &mut mpsc::Receiver<Taken>,
    tabs: &mut watch::Receiver<Tabs>,
    shown: &mut Shown,
) -> Result<(), Fault> {
    let session = &steps.session;
    loop {
        let due = shown.last.as_ref().map(|(due, ..)| *due);
        tokio::select! {
            biased;
            Some(inputs) = session.next_inputs() => {
                if inputs.is_too_late() {
                    continue;
                }
                let mut done = Ok(());
                for input in &inputs.inputs {
                    if input.is_step() {
                        done = steps.begin(input).await;
                    } else {
                        acts.input(input).await?;
                    }
                    if done.is_err() {
                        break;
                    }
                }
                match done {
                    Ok(()) => inputs.sent(),
                    Err(why) => inputs.refused(why),
                }
            }
            Ok(()) = tabs.changed() => follow(steps, acts, tabs, shown).await?,
            Some(Taken { session: tab, picture: frame }) = taken.recv() => {
                let Ok(Frame { data, metadata, session_id }) = serde_json::from_value(frame) else { continue };
                if let Some(picture) = picture(data, &metadata).filter(|_| tab == shown.tab) {
                    session.shows(picture);
                }
                shown.last = Some((Instant::now() + BETWEEN, tab, session_id));
            }
            () = sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() => {
                if let Some((_, tab, number)) = shown.last.take() {
                    let confirmed = json!({ "sessionId": number });
                    if acts.line.ask(&tab, "Page.screencastFrameAck", confirmed).await == Err(Fault::Gone) {
                        return Err(Fault::Gone);
                    }
                }
            }
            () = session.until_left() => return Ok(()),
        }
    }
}

/// To the tab that is used now, and its address.
async fn follow(
    steps: &Steps,
    acts: &Acts,
    tabs: &mut watch::Receiver<Tabs>,
    shown: &mut Shown,
) -> Result<(), Fault> {
    let (tab, address) = {
        let tabs = tabs.borrow_and_update();
        let Some(tab) = tabs.tab().filter(|tab| tab.is_ready) else { return Ok(()) };
        (tab.session.clone(), tab.address.clone())
    };
    if !address.is_empty() && address != shown.address {
        steps.session.is_at(address.clone());
        shown.address = address;
    }
    if tab != shown.tab {
        acts.line.ask(&shown.tab, "Page.stopScreencast", json!({})).await.ok();
        let wanted = json!({ "format": "jpeg", "quality": 50, "maxWidth": 1280, "maxHeight": 1280 });
        if acts.line.ask(&tab, "Page.startScreencast", wanted).await == Err(Fault::Gone) {
            return Err(Fault::Gone);
        }
        (shown.tab, shown.last) = (tab, None);
    }
    Ok(())
}
