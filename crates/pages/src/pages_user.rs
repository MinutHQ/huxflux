//! What the user does with the browser as a whole, such as going to an address. The driver does it, as for the agent.

use std::{
    sync::{Arc, Weak},
    time::Duration,
};

use huxflux_kernel::{Error, Result};
use huxflux_live::Session;
use huxflux_protocol::{ScreenDialog, ScreenInput};
use serde::Deserialize;
use tokio::{
    sync::{Mutex, OwnedMutexGuard},
    time::{sleep, timeout},
};

use crate::{
    pages_box::{Open, act},
    pages_driver::Driver,
    pages_words::{Step, understood},
};

/// Looking for a dialog takes a moment, so a step waits a little.
const PATIENCE: Duration = Duration::from_secs(2);
/// No picture shows a dialog, and no message tells of it.
const LOOKS_EVERY: Duration = Duration::from_millis(500);
const LONGEST_MESSAGE: usize = 1000;
const DIALOG: &str = "dialog";

pub(crate) struct Steps {
    pub(crate) open: Weak<Mutex<Option<Open>>>,
    pub(crate) driver: Driver,
    pub(crate) session: Arc<Session>,
}

impl Steps {
    /// Without a browser. Somebody watches.
    #[cfg(test)]
    pub(crate) async fn watched() -> Self {
        let screens = huxflux_live::Screens::default();
        let (workspace, client) =
            (huxflux_kernel::WorkspaceId::generate(), huxflux_kernel::ClientId::generate());
        let place = huxflux_protocol::ScreenPlace { workspace, client };
        let session = screens.open(workspace, "Not yet.");
        let asked = huxflux_protocol::WatchScreen { place, after: None, wait_ms: 0 };
        screens.watch(asked).await.unwrap();
        Self { open: Weak::new(), driver: Driver::built_in().unwrap(), session }
    }

    /// Returns when it has begun, because a slow page can take long. No other command can come in between, neither
    /// the user's nor the agent's.
    pub(crate) async fn begin(&self, input: &ScreenInput) -> Result<()> {
        let (name, values) = step(input)?;
        if !self.driver.commands.contains_key(name) {
            return Err(Error::invalid("browser_command", format!("{} can't do this.", self.driver.program)));
        }
        let busy = || Error::conflict("screen_busy", "The browser still does the last thing. Try again.");
        let open = self.open.upgrade().ok_or_else(busy)?;
        let open = timeout(PATIENCE, open.lock_owned()).await.map_err(|_| busy())?;
        let (driver, session) = (self.driver.clone(), Arc::clone(&self.session));
        // Whether it worked is in the picture, as in any browser.
        tokio::spawn(async move { run(open, &driver, &session, name, &values).await });
        Ok(())
    }

    /// Tells the user what the page asks, while they have control. Never ends by itself.
    pub(crate) async fn follow_dialogs(self) {
        if !self.driver.commands.contains_key(DIALOG) {
            return;
        }
        loop {
            self.session.until_held().await;
            while self.session.is_held() {
                if let Some(Ok(open)) = self.open.upgrade().map(Mutex::try_lock_owned)
                    && let Some(text) = run(open, &self.driver, &self.session, DIALOG, &[]).await
                {
                    self.session.asks(dialog(&text));
                }
                sleep(LOOKS_EVERY).await;
            }
            self.session.asks(None);
        }
    }
}

/// Ends with the agent's program, also in the middle.
async fn run(
    mut open: OwnedMutexGuard<Option<Open>>,
    driver: &Driver,
    session: &Session,
    name: &str,
    values: &[String],
) -> Option<String> {
    let mut is_open = session.is_open();
    tokio::select! {
        answers = act(&mut open, driver, session, name, values) => {
            answers.ok()?.pop().map(|answered| answered.text)
        }
        _ = is_open.wait_for(|is_open| !is_open) => None,
    }
}

fn step(input: &ScreenInput) -> Result<(&'static str, Vec<String>)> {
    let words = match input {
        ScreenInput::Open { address } => vec!["open".into(), address.0.clone()],
        ScreenInput::Back => vec!["back".into()],
        ScreenInput::Accept { text: Some(text) } => return Ok(("answer", vec![text.0.clone()])),
        ScreenInput::Accept { text: None } => vec!["accept".into()],
        ScreenInput::Dismiss => vec!["dismiss".into()],
        _ => Vec::new(),
    };
    // A port of `localhost` that only the user names stays closed, because the agent could ask them to open it.
    match understood(&words) {
        Ok(Step::Run { name, values, .. }) => Ok((name, values)),
        // The error of the agent repeats the address.
        _ => Err(Error::invalid("invalid_input", "This is not the address of a web page.")),
    }
}

#[derive(Deserialize)]
struct Status {
    data: Data,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Data {
    has_dialog: bool,
    #[serde(default)]
    message: String,
    #[serde(default, rename = "type")]
    kind: String,
}

fn dialog(text: &str) -> Option<ScreenDialog> {
    let Status { data } = serde_json::from_str(text.trim()).ok()?;
    let is_shown = |c: &char| !c.is_control() || *c == '\n';
    data.has_dialog.then(|| ScreenDialog {
        message: data.message.chars().filter(is_shown).take(LONGEST_MESSAGE).collect(),
        wants_text: data.kind == "prompt",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use huxflux_protocol::Typed;

    #[test]
    fn only_web_pages_are_opened_and_an_error_repeats_nothing() {
        let open = |address: &str| step(&ScreenInput::Open { address: Typed(address.into()) });
        assert_eq!(open("https://a.dev/x").unwrap(), ("open", vec!["https://a.dev/x".into()]));
        for wrong in ["file:///etc/hunter2", "javascript:hunter2", "--args hunter2"] {
            let error = open(wrong).unwrap_err();
            assert_eq!(error.code(), "invalid_input");
            assert!(!error.message().contains("hunter2"));
        }
        assert!(step(&ScreenInput::Text { text: Typed("open".into()) }).is_err());
    }

    #[test]
    fn what_a_page_asks_is_told_without_the_rest() {
        let told =
            r#"{"success":true,"data":{"hasDialog":true,"message":"Your\u0007 name?","type":"prompt"}}"#;
        assert_eq!(dialog(told), Some(ScreenDialog { message: "Your name?".into(), wants_text: true }));
        assert_eq!(dialog(r#"{"success":true,"data":{"hasDialog":false}}"#), None);
        assert_eq!(dialog("No"), None);
        let long = format!(r#"{{"data":{{"hasDialog":true,"message":"{}"}}}}"#, "x".repeat(5000));
        assert_eq!(dialog(&long).unwrap().message.len(), LONGEST_MESSAGE);
    }
}
