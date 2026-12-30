use std::time::Duration;

use anyhow::bail;
use tokio::time::{Instant, sleep};

use crate::{cli_api::HubApi, qr_code};

/// How long the hub gets to reach the relay before this says that it goes on trying.
const TO_CONNECT: Duration = Duration::from_secs(15);
const TO_SIGN_IN: Duration = Duration::from_mins(10);
const LOOK_EVERY: Duration = Duration::from_millis(200);

/// Chooses a relay, or `off`, and signs in there if it asks for it.
#[expect(clippy::print_stdout, reason = "for the user")]
pub(crate) async fn use_relay(hub: &HubApi, relay: String) -> anyhow::Result<()> {
    if relay == "off" {
        return hub.use_relay(None).await;
    }
    hub.use_relay(Some(relay)).await?;
    let mut until = Instant::now() + TO_CONNECT;
    let mut signing_in = false;
    loop {
        let remote = hub.remote().await?;
        match (remote.state.as_str(), remote.problem) {
            ("connected", _) => {
                let who = remote.account.map(|account| format!(" as {account}")).unwrap_or_default();
                println!("Connected{who}. `huxflux remote` shows a QR code that adds an app.");
                return Ok(());
            }
            ("signed_out", _) if !signing_in => {
                let started = hub.sign_in().await?;
                println!("{}", qr_code(&started.address)?);
                println!("Open this address on any device, and sign in if it shows {}:", started.code);
                println!("{}", started.address);
                (signing_in, until) = (true, Instant::now() + TO_SIGN_IN);
            }
            ("off", _) => bail!("The relay was switched off."),
            (_, Some(problem)) if !signing_in => {
                println!("Not connected yet: {problem} The hub goes on trying.");
                return Ok(());
            }
            _ => {}
        }
        if Instant::now() > until {
            if signing_in {
                bail!("Nobody signed in for too long. Run this again to start over.");
            }
            println!("Not connected yet. The hub goes on trying.");
            return Ok(());
        }
        sleep(LOOK_EVERY).await;
    }
}
