//! Signing in to a relay that asks who the user is. It gives no access to a hub.

use std::sync::Arc;

use huxflux_tunnel::SignIn as Started;
use url::Url;

use crate::{sdk_hubs::Inner, sdk_problem::Result};

/// The user opens `address` in a browser, checks that it shows `code`, and signs in there.
pub struct SignIn {
    pub address: String,
    pub code: String,
    relay: Url,
    started: Arc<Started>,
    sdk: Arc<Inner>,
}

impl SignIn {
    pub(crate) fn new(relay: Url, started: Started, sdk: Arc<Inner>) -> Self {
        let (address, code) = (started.address.to_string(), started.code.clone());
        Self { address, code, relay, started: Arc::new(started), sdk }
    }

    /// Returns the email address of the user once they have signed in. All hubs at this relay then connect.
    pub async fn finish(&self) -> Result<String> {
        let (started, sdk, relay) = (Arc::clone(&self.started), Arc::clone(&self.sdk), self.relay.clone());
        self.sdk
            .work
            .run(async move {
                let signed_in = started.wait().await?;
                sdk.signed_in(relay, signed_in.refresh).await?;
                Ok(signed_in.account)
            })
            .await
    }
}
