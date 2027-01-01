//! Lets a relay tell the user's devices that this hub is away.

use huxflux_kernel::Result;
use huxflux_notifications::Away;
use huxflux_remote::LastWords;
use serde_json::Value;

pub(crate) struct FromAway(pub(crate) Away);

#[async_trait::async_trait]
impl LastWords for FromAway {
    async fn current(&self) -> Result<Value> {
        self.0.current().await
    }

    fn depend_on(&self, topic: &str) -> bool {
        Away::depends_on(topic)
    }

    async fn told(&self, mark: &str) -> Result<()> {
        self.0.told(mark).await
    }
}
