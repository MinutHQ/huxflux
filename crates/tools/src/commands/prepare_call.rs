use std::sync::Arc;

use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_store::Store;
use serde_json::Value;

use crate::{tools_queries::authenticate, tools_registry::Tools};

/// What `call_tool` needs. This can take a while, so it runs outside of any transaction.
pub async fn prepare_call(
    store: &Store,
    tools: &Arc<Tools>,
    token: &str,
    name: &str,
    arguments: Value,
) -> Result<Value> {
    let (known, token, called) = (Arc::clone(tools), token.to_owned(), name.to_owned());
    let identity = store.read(move |connection| {
        let identity = authenticate(connection, &known, &token)?;
        known.usable(connection, identity.role, &called)?;
        Ok(identity)
    });
    let identity = identity.await?;
    tools.find(identity.role, name)?.before_call(store, Caller::Agent(identity.subject), arguments).await
}
