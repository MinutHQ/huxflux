//! Keeps a certificate for the hub's web address, for as long as the user wants one and the relay is there.

use std::{convert::Infallible, sync::Arc, time::Duration};

use huxflux_kernel::Result;
use huxflux_protocol::Event;
use huxflux_store::{NewEvent, Store};
use reqwest::Client;
use tokio::{
    select,
    sync::broadcast::{Receiver, error::RecvError},
    time::sleep,
};

use crate::{
    commands::set_outside::OUTSIDE_SET,
    remote_issuer::{Refused, account, order, serve_with},
    remote_outside_model::{Doorway, Issued, Setting, WebAddress, wait_after},
    remote_outside_store as saved,
};

/// Looks at least this often, because a computer that sleeps doesn't count the time.
const LOOK_EVERY: Duration = Duration::from_hours(1);
/// Not sooner, even if the new certificate looks as if it had to be renewed at once.
const AFTER_SUCCESS: Duration = Duration::from_hours(12);
const WHEN_LIMITED: Duration = Duration::from_hours(6);

pub(crate) struct Certificates<'a> {
    pub(crate) store: &'a Store,
    pub(crate) http: &'a Client,
    pub(crate) doorway: &'a Doorway,
}

impl Certificates<'_> {
    pub(crate) async fn keep(&self) -> Result<Infallible> {
        let mut events = self.store.subscribe();
        loop {
            let looking = async {
                let wait = self.look().await?;
                self.tell().await?;
                sleep(wait).await;
                Ok(())
            };
            // An order that is no longer wanted ends in the middle.
            let looked: Result<()> = select! {
                looked = looking => looked,
                () = self.doorway.told.notified() => Ok(()),
                () = changed(&mut events) => Ok(()),
            };
            looked?;
        }
    }

    /// Returns how long nothing has to be done.
    async fn look(&self) -> Result<Duration> {
        let address = self.doorway.address();
        let name = address.as_ref().map(|address| address.name.clone()).unwrap_or_default();
        let read = self
            .store
            .read(move |connection| Ok((saved::setting(connection)?, saved::issued(connection, &name)?)));
        let (setting, issued) = read.await?;
        let Some((setting, WebAddress { name, .. })) = setting.filter(|setting| setting.is_on).zip(address)
        else {
            self.doorway.set_certificate(None);
            return Ok(LOOK_EVERY);
        };
        self.use_certificate(issued.as_ref())?;
        let now = self.store.clock.now().as_millisecond();
        let due = issued.map_or(now, |issued| issued.about.renew_at_ms());
        let wait = due.max(setting.again_at_ms.unwrap_or(now)) - now;
        if let Ok(wait @ 1..) = u64::try_from(wait) {
            return Ok(Duration::from_millis(wait).min(LOOK_EVERY));
        }
        let _asking = self.doorway.asking();
        self.tell().await?;
        self.renew(setting, name).await?;
        // The next look says when.
        Ok(Duration::ZERO)
    }

    fn use_certificate(&self, issued: Option<&Issued>) -> Result<()> {
        let ready = issued.map(serve_with).transpose()?;
        self.doorway.set_certificate(issued.map(|issued| issued.about.clone()).zip(ready));
        Ok(())
    }

    /// Saved as a failure before it starts, so that a hub that stops in the middle can't ask again and again.
    async fn renew(&self, setting: Setting, name: String) -> Result<()> {
        let failures = setting.failures.saturating_add(1);
        self.save_try(failures, None, wait_after(failures)).await?;
        match self.get(&setting, &name).await {
            Ok(issued) => {
                self.save_try(0, None, AFTER_SUCCESS).await?;
                self.store.write(move |tx| saved::save_issued(tx.connection(), &name, &issued)).await
            }
            Err(Refused { reason, is_limited }) => {
                tracing::warn!("no certificate for the hub's web address: {reason}");
                let wait = wait_after(failures);
                let wait = if is_limited { wait.max(WHEN_LIMITED) } else { wait };
                self.save_try(failures, Some(reason), wait).await
            }
        }
    }

    async fn get(&self, setting: &Setting, name: &str) -> Result<Issued, Refused> {
        let (account, new) = account(self.http, &setting.issuer, setting.account.as_deref()).await?;
        if let Some(new) = new {
            let issuer = setting.issuer.clone();
            self.store.write(move |tx| saved::save_account(tx.connection(), &issuer, &new)).await?;
        }
        order(&account, name, self.doorway).await
    }

    async fn save_try(&self, failures: u32, problem: Option<String>, wait: Duration) -> Result<()> {
        let again = self.store.clock.now().as_millisecond() + i64::try_from(wait.as_millis())?;
        let save = move |tx: &mut huxflux_store::Tx<'_>| {
            saved::save_try(tx.connection(), failures, problem.as_deref(), again)
        };
        self.store.write(save).await
    }

    /// Apps look at the address again.
    async fn tell(&self) -> Result<()> {
        let doorway = self.doorway.clone();
        self.store
            .write(move |tx| {
                let (setting, now) = (saved::setting(tx.connection())?, tx.now().as_millisecond());
                let outside = doorway.overview(setting, vec![], now);
                if !doorway.is_news(&outside) {
                    return Ok(());
                }
                let data = serde_json::to_value(outside)?;
                tx.publish(NewEvent {
                    topic: "remote".into(),
                    kind: "remote.outside_changed",
                    actor: None,
                    data,
                })
            })
            .await
    }
}

/// Returns when the user may have turned it on or off.
pub(crate) async fn changed(events: &mut Receiver<Arc<Event>>) {
    loop {
        match events.recv().await {
            Ok(event) if event.kind != OUTSIDE_SET => {}
            Ok(_) | Err(RecvError::Lagged(_)) => return,
            // The hub stops.
            Err(RecvError::Closed) => std::future::pending().await,
        }
    }
}
