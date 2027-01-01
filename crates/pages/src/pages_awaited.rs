//! The first picture of a page. Browsers can forget it if they were asked for pictures just while the page opened, and a
//! page that stays still gets no other. Asking again brings it.

use std::{future::pending, time::Duration};

use tokio::time::{Instant, sleep_until};

const PATIENCE: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(crate) struct Awaited(Option<Instant>);

impl Awaited {
    pub(crate) fn opened(&mut self) {
        self.0 = Some(Instant::now() + PATIENCE);
    }

    pub(crate) fn came(&mut self) {
        self.0 = None;
    }

    /// Returns when the picture should be there and isn't.
    pub(crate) async fn is_missing(&self) {
        match self.0 {
            Some(by) => sleep_until(by).await,
            None => pending().await,
        }
    }
}
