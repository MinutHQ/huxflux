use std::sync::Arc;

use tokio_util::sync::CancellationToken;

/// A session with at least one connection. They all end with it.
#[derive(Default)]
pub(crate) struct Open {
    pub(crate) ended: CancellationToken,
}

/// Someone who signed in, for as long as their connection is open.
#[derive(Clone)]
pub(crate) struct Guest {
    pub(crate) owner: String,
    pub(crate) open: Arc<Open>,
}

impl Guest {
    pub(crate) fn ended(&self) -> CancellationToken {
        self.open.ended.clone()
    }
}
