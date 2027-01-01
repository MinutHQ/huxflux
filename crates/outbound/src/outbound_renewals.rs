use std::sync::Arc;

use huxflux_commonartifacts::Code;
use tokio::sync::Mutex;
use url::Url;

use crate::{
    outbound_credentials::Credentials,
    outbound_network::Network,
    outbound_oauth::{App, renew},
    outbound_trouble::{Outcome, Trouble},
};

/// Where a feature keeps one sign-in.
pub trait Kept: Sync {
    fn saved(&self) -> impl Future<Output = Outcome<Credentials>> + Send;
    fn save(&self, new: Credentials) -> impl Future<Output = Outcome<()>> + Send;
    /// The server has ended it.
    fn ended(&self) -> impl Future<Output = Outcome<()>> + Send;
}

/// Renews one at a time: many servers end a sign-in when the same refresh token comes twice.
#[derive(Clone, Default)]
pub struct Renewals(Arc<Mutex<()>>);

impl Renewals {
    /// A token that works. One that the server has `refused` is renewed as well, even if it should still work.
    pub async fn token(
        &self,
        network: &Network,
        (app, server): (App, &Url),
        kept: &impl Kept,
        now_ms: i64,
        refused: Option<&str>,
    ) -> Outcome<String> {
        let is_good = |one: &Credentials| one.due(now_ms).is_none() && refused != Some(&*one.token);
        let credentials = kept.saved().await?;
        if is_good(&credentials) {
            return Ok(credentials.token);
        }
        let _one = self.0.lock().await;
        // Someone else may have been faster.
        let old = kept.saved().await?;
        if is_good(&old) {
            return Ok(old.token);
        }
        let due = old.renewal.as_ref().and_then(|one| Some((one, one.refresh_token.as_deref()?)));
        let renewed = match due {
            Some(due) => renew(network, app, server, due, now_ms).await,
            None => Err(Trouble::Refused(Code::NotSignedIn)),
        };
        match renewed {
            Ok(new) => {
                let token = new.token.clone();
                kept.save(new).await?;
                Ok(token)
            }
            Err(Trouble::Refused(code)) if code != Code::RateLimited => {
                kept.ended().await?;
                Err(Trouble::Refused(Code::NotSignedIn))
            }
            Err(trouble) => Err(trouble),
        }
    }
}
