//! Ends sign-ins that the hub no longer needs, even if it stops or can't reach the relay in between.

use std::{convert::Infallible, future::pending, time::Duration};

use futures_util::future::join_all;
use huxflux_kernel::{Error, Result};
use huxflux_store::Store;
use huxflux_tunnel::Session;
use reqwest::Client;
use tokio::{select, sync::Notify, time::sleep};

use crate::remote_store;

/// How long to wait for a relay that could not be reached.
const AGAIN: Duration = Duration::from_mins(10);
/// By then the relay has forgotten an unused sign-in by itself.
const LONGEST: Duration = Duration::from_hours(90 * 24);

/// `more` says that there may be more to end.
pub(crate) async fn keep_ending(store: &Store, http: &Client, more: &Notify) -> Result<Infallible> {
    loop {
        let left = end_all(store, http).await?;
        let later = async { if left { sleep(AGAIN).await } else { pending().await } };
        select! {
            () = later => {}
            () = more.notified() => {}
        }
    }
}

/// Whether some are left, because their relay didn't answer.
pub(crate) async fn end_all(store: &Store, http: &Client) -> Result<bool> {
    let oldest = store.clock.now().as_millisecond() - i64::try_from(LONGEST.as_millis())?;
    let ended = store.write(move |tx| remote_store::ended(tx.connection(), oldest)).await?;
    let ending = ended.into_iter().map(async |(url, refresh)| {
        if let Err(error) = Session::new(http.clone(), url, refresh.clone()).end().await {
            tracing::debug!("the relay does not know yet that a sign-in ended: {error}");
            return Ok(true);
        }
        store.write(move |tx| remote_store::forget_ended(tx.connection(), &refresh)).await?;
        Ok::<_, Error>(false)
    });
    let left = join_all(ending).await.into_iter().collect::<Result<Vec<_>>>()?;
    Ok(left.contains(&true))
}

#[cfg(test)]
mod tests {
    use huxflux_kernel::Supervisor;
    use huxflux_policy::Caller::User;
    use huxflux_store::Clock;
    use huxflux_tunnel::SignedIn;
    use jiff::Timestamp;
    use tempfile::TempDir;

    use super::*;
    use crate::{relay, sign_in, use_relay};

    /// Nothing listens there.
    const ONE: &str = "http://127.0.0.1:1/";
    const TWO: &str = "http://127.0.0.1:1/two";

    fn store(clock: Clock) -> (Store, TempDir) {
        let folder = TempDir::new().unwrap();
        let migrations = [huxflux_access::MIGRATIONS, crate::MIGRATIONS].concat();
        let (store, service) =
            Store::open_with_clock(&folder.path().join("hub.db"), &migrations, clock).unwrap();
        tokio::spawn(Supervisor::new(Duration::from_secs(5)).with(service).run(pending()));
        (store, folder)
    }

    async fn ended(store: &Store) -> Vec<String> {
        let ended = store.write(|tx| remote_store::ended(tx.connection(), 0)).await.unwrap();
        ended.into_iter().map(|(url, refresh)| format!("{refresh} at {url}")).collect()
    }

    async fn choose(store: &Store, url: Option<&'static str>) {
        store.write(move |tx| use_relay(tx, User, url)).await.unwrap();
    }

    async fn signed_in(store: &Store, refresh: &str) {
        let now = store.read(relay).await.unwrap().unwrap();
        let signed_in = SignedIn { refresh: refresh.into(), account: "alice@example.com".into() };
        assert!(store.write(move |tx| sign_in(tx, User, &now, signed_in)).await.unwrap());
    }

    #[tokio::test]
    async fn every_sign_in_that_is_no_longer_needed_is_kept_until_it_ended() {
        let (store, _folder) = store(Clock::default());
        choose(&store, Some(ONE)).await;
        let one = store.read(relay).await.unwrap().unwrap();
        signed_in(&store, "a").await;
        assert_eq!(ended(&store).await.len(), 0);
        signed_in(&store, "b").await;
        assert_eq!(ended(&store).await, [format!("a at {ONE}")], "signed in again");
        choose(&store, Some(ONE)).await;
        assert_eq!(ended(&store).await.len(), 1, "the same relay again changes nothing");
        choose(&store, Some(TWO)).await;
        signed_in(&store, "c").await;
        let late = SignedIn { refresh: "d".into(), account: "alice@example.com".into() };
        assert!(!store.write(move |tx| sign_in(tx, User, &one, late)).await.unwrap());
        choose(&store, None).await;
        let all =
            [format!("a at {ONE}"), format!("b at {ONE}"), format!("c at {TWO}"), format!("d at {ONE}")];
        assert_eq!(ended(&store).await, all);
    }

    #[tokio::test]
    async fn a_relay_that_never_answers_is_given_up_once_it_has_forgotten_the_sign_in() {
        let clock = Clock::stopped_at(Timestamp::UNIX_EPOCH);
        let (store, _folder) = store(clock.clone());
        choose(&store, Some(ONE)).await;
        signed_in(&store, "a").await;
        choose(&store, None).await;
        let http = crate::remote_service::http().unwrap();
        clock.advance(LONGEST);
        assert!(end_all(&store, &http).await.unwrap());
        assert_eq!(ended(&store).await.len(), 1);
        clock.advance(Duration::from_secs(1));
        assert!(!end_all(&store, &http).await.unwrap());
        assert_eq!(ended(&store).await.len(), 0);
    }
}
