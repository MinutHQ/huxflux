//! Signs the hub in to a relay that asks for it, while the user is in their browser.

use huxflux_kernel::{Error, Result};
use huxflux_policy::Caller;
use huxflux_tunnel::sign_in as start_sign_in;
use huxflux_web::Web;
use tokio::{select, time::Instant};
use url::Url;

use crate::{commands::sign_in::sign_in, remote_model::Remote, remote_service::http, remote_store};

/// What the user needs to sign in.
pub(crate) struct Started {
    pub(crate) address: Url,
    pub(crate) code: String,
    pub(crate) expires_at_ms: i64,
}

/// Returns at once. The hub waits for the user by itself, and connects when they are done.
pub(crate) async fn start(web: Web, remote: &Remote, caller: Caller) -> Result<Started> {
    caller.require_user()?;
    let relay = web.store.read(remote_store::relay).await?;
    let relay = relay.ok_or_else(|| Error::conflict("no_relay", "Choose a relay first."))?;
    let started = start_sign_in(&http()?, &relay.url, &own_name()).await?;
    let left = started.ends.saturating_duration_since(Instant::now());
    let expires_at_ms = web.store.clock.now().as_millisecond() + i64::try_from(left.as_millis())?;
    let (address, code) = (started.address.clone(), started.code.clone());
    let replaced = remote.next_sign_in();
    let remote = remote.clone();
    let (tasks, stop) = (web.tasks.clone(), web.stop.clone());
    tasks.spawn(async move {
        let signed_in = select! {
            () = stop.cancelled() => return,
            () = replaced.cancelled() => return,
            signed_in = started.wait() => signed_in,
        };
        let saved = match signed_in {
            Ok(signed_in) => web.store.write(move |tx| sign_in(tx, caller, &relay, signed_in)).await,
            Err(error) => Err(error),
        };
        match saved {
            Ok(true) => {}
            Ok(false) => remote.sign_in_ended.notify_one(),
            Err(error) => tracing::warn!("the hub is not signed in to its relay: {error}"),
        }
    });
    Ok(Started { address, code, expires_at_ms })
}

/// As the user knows this computer.
pub(crate) fn own_name() -> String {
    gethostname::gethostname().to_string_lossy().into_owned()
}
