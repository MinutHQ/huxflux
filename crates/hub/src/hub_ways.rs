use std::path::Path;

use huxflux_notifications::Ways;
use huxflux_push::{Email, HubKey, WebPush, Webhook};

use crate::hub_home;

/// Where the operator of a push service finds out what this program is.
pub(crate) const CONTACT: &str = env!("CARGO_PKG_REPOSITORY");

/// Those that come with Huxflux. Call it after `Hub::open`, which makes the folder.
pub async fn built_in_ways(home: &Path) -> anyhow::Result<Ways> {
    let key = hub_home::key(home, "push-key", HubKey::generate).await?;
    let failed = |error: huxflux_kernel::Error| anyhow::anyhow!("{error}");
    let key = HubKey::new(&key, CONTACT).map_err(failed)?;
    let (push, webhook) = (WebPush::new(key).map_err(failed)?, Webhook::new().map_err(failed)?);
    let email = Email::new(&[]).map_err(failed)?;
    Ok(Ways::new(vec![Box::new(push), Box::new(webhook), Box::new(email)]))
}
