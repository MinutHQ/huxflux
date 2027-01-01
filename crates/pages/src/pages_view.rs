//! Shows a browser next to our limits to whoever watches, and passes on what the user does there.

use std::{collections::VecDeque, time::Duration};

use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{
    sync::{mpsc, watch},
    time::{Instant, sleep, sleep_until},
};

use crate::{
    pages_awaited::Awaited,
    pages_hold::Acts,
    pages_line::Fault,
    pages_messages::{Size, picture},
    pages_tabs::Tabs,
    pages_user::Steps,
};

/// At most 10 pictures a second, because the next one only comes after an earlier one was confirmed.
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
        stop(&acts, &shown.tab).await;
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
    unconfirmed: Unconfirmed,
    first: Awaited,
}

/// The browser has up to two pictures under way, and counts. If one was never confirmed, it would soon send none.
#[derive(Default)]
struct Unconfirmed {
    all: VecDeque<(String, u64)>,
    due: Option<Instant>,
}

impl Unconfirmed {
    fn add(&mut self, tab: String, number: u64) {
        self.all.push_back((tab, number));
        self.due.get_or_insert_with(|| Instant::now() + BETWEEN);
    }

    fn take(&mut self) -> Option<(String, u64)> {
        let next = self.all.pop_front();
        self.due = (!self.all.is_empty()).then(|| Instant::now() + BETWEEN);
        next
    }
}

/// Also ends when a new page has no picture, to ask for it again.
async fn pass_on(
    steps: &Steps,
    acts: &Acts,
    taken: &mut mpsc::Receiver<Taken>,
    tabs: &mut watch::Receiver<Tabs>,
    shown: &mut Shown,
) -> Result<(), Fault> {
    let session = &steps.session;
    loop {
        let due = shown.unconfirmed.due;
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
                    shown.first.came();
                    session.shows(picture);
                }
                shown.unconfirmed.add(tab, session_id);
            }
            () = sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() => {
                if let Some((tab, number)) = shown.unconfirmed.take() {
                    let confirmed = json!({ "sessionId": number });
                    if acts.line.ask(&tab, "Page.screencastFrameAck", confirmed).await == Err(Fault::Gone) {
                        return Err(Fault::Gone);
                    }
                }
            }
            () = session.until_left() => return Ok(()),
            () = shown.first.is_missing() => return Ok(()),
        }
    }
}

async fn stop(acts: &Acts, tab: &str) {
    if !tab.is_empty() {
        acts.line.ask(tab, "Page.stopScreencast", json!({})).await.ok();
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
        shown.first.opened();
    }
    if tab != shown.tab {
        stop(acts, &shown.tab).await;
        shown.tab.clear();
        let wanted = json!({ "format": "jpeg", "quality": 50, "maxWidth": 1280, "maxHeight": 1280 });
        match acts.line.ask(&tab, "Page.startScreencast", wanted).await {
            Err(Fault::Gone) => return Err(Fault::Gone),
            // It can't while one page takes the place of another. That ends with a change, and then this tries again.
            Err(Fault::Said(_)) => return Ok(()),
            Ok(_) => {}
        }
        (shown.tab, shown.unconfirmed) = (tab, Unconfirmed::default());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use tokio::time::timeout;

    use super::*;
    use crate::{pages_line::Line, pages_tabs::Tab};

    #[test]
    fn each_picture_is_confirmed_and_no_two_at_once() {
        let mut unconfirmed = Unconfirmed::default();
        for _ in 0..2 {
            unconfirmed.add("s1".into(), 7);
        }
        let first = unconfirmed.due.unwrap();
        assert_eq!(unconfirmed.take(), Some(("s1".into(), 7)));
        assert!(unconfirmed.due.unwrap() > first - BETWEEN / 2);
        assert_eq!(unconfirmed.take(), Some(("s1".into(), 7)));
        assert!(unconfirmed.due.is_none() && unconfirmed.take().is_none());
    }

    /// Whether it would ask the browser again, while somebody still watches a page that stays still.
    async fn asks_again(has_picture: bool) -> bool {
        let (steps, acts) = (Steps::watched().await, Acts::new(Line::willing()));
        acts.change(|tabs| {
            let (session, address) = ("s1".to_owned(), "http://localhost/new".to_owned());
            tabs.now.clone_from(&session);
            tabs.all.push(Tab { session, address, is_ready: true, ..Tab::default() });
        });
        let (sender, mut taken) = mpsc::channel(1);
        if has_picture {
            let size = json!({ "deviceWidth": 1280, "deviceHeight": 720 });
            let picture = json!({ "data": "/9j/4AAQ", "metadata": size, "sessionId": 1 });
            sender.send(Taken { session: "s1".into(), picture }).await.unwrap();
        }
        let (mut tabs, mut shown) = (acts.tabs.subscribe(), Shown::default());
        tabs.mark_changed();
        let watching = pass_on(&steps, &acts, &mut taken, &mut tabs, &mut shown);
        timeout(PAUSE * 2, watching).await.is_ok()
    }

    #[tokio::test(start_paused = true)]
    async fn a_page_without_a_picture_is_asked_for_again() {
        assert!(asks_again(false).await);
        assert!(!asks_again(true).await);
    }
}
