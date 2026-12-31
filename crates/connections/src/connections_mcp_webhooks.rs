//! `events/subscribe` and `events/unsubscribe`, for events that the hub sends to an address of the client.

use huxflux_kernel::{ConnectionId, ErrorKind};
use huxflux_tools::{McpRefusal, McpRequest};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

use crate::{
    commands::{
        subscribe::{Subscribed, subscribe},
        unsubscribe::unsubscribe,
    },
    connections_follow::Desk,
    connections_mcp_events::{NOT_FOUND, Only, UNSUPPORTED, cursor, existing, read, refuse},
    connections_mcp_tasks::time,
    connections_webhooks_model::{Delivery, Lifetime, NewWebhook, Secret},
};

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Asked {
    name: String,
    #[serde(default)]
    arguments: Only,
    delivery: Target,
    cursor: Option<String>,
    max_age_ms: Option<u64>,
    #[serde(default, rename = "ttlMs", deserialize_with = "lifetime")]
    lifetime: Lifetime,
}

#[derive(Clone, Deserialize)]
struct Target {
    mode: Option<String>,
    url: String,
    secret: Option<String>,
}

/// `null` means without an end, and nothing means as long as is usual.
fn lifetime<'de, D: Deserializer<'de>>(given: D) -> Result<Lifetime, D::Error> {
    let given = Option::<std::num::NonZeroU64>::deserialize(given)?;
    Ok(given.map_or(Lifetime::Forever, |ms| Lifetime::Ms(ms.get())))
}

pub(crate) async fn add(desk: &Desk, me: ConnectionId, request: &McpRequest) -> Result<Value, McpRefusal> {
    if let Some(mode) = request.params.pointer("/delivery/mode").filter(|mode| **mode != json!("webhook")) {
        let data = json!({ "feature": "deliveryMode", "value": mode });
        return Err(request.refuse(UNSUPPORTED, "The mode has to be `webhook`.", Some(data)));
    }
    let Asked { name, arguments, delivery, cursor: from, max_age_ms, lifetime } = read(request)?;
    existing(&name, request)?;
    if delivery.mode.is_none() {
        return Err(request.invalid("`delivery.mode` is missing."));
    }
    let secret = Secret::try_from(delivery.secret.unwrap_or_default());
    let new = NewWebhook {
        name,
        request: arguments.request,
        url: delivery.url,
        secret: secret.map_err(|error| request.invalid(error.message()))?,
        cursor: cursor(from.as_deref(), request)?,
        max_age_ms,
        lifetime,
    };
    let added = desk.web.store.write(move |tx| subscribe(tx, me, &new)).await;
    added.map(|added| shown(&added)).map_err(|error| refuse(request, &error))
}

fn shown(added: &Subscribed) -> Value {
    let mut shown = json!({
        "id": added.id, "refreshBefore": time(added.expires_at_ms),
        "cursor": added.cursor.to_string(), "truncated": added.truncated,
    });
    if let (Some(shown), Some(Delivery { is_active, last_at_ms, last_error, failed_since_ms })) =
        (shown.as_object_mut(), &added.delivery)
    {
        let mut status = json!({
            "active": is_active, "lastDeliveryAt": last_at_ms.map(time), "lastError": last_error,
        });
        if let (Some(status), Some(since)) = (status.as_object_mut(), failed_since_ms) {
            status.insert("failedSince".into(), json!(time(*since)));
        }
        shown.insert("deliveryStatus".into(), status);
    }
    shown
}

pub(crate) async fn remove(desk: &Desk, me: ConnectionId, request: &McpRequest) -> Result<Value, McpRefusal> {
    let Asked { name, arguments, delivery, .. } = read(request)?;
    let removed =
        desk.web.store.write(move |tx| unsubscribe(tx, me, &name, arguments.request, &delivery.url));
    match removed.await {
        Ok(()) => Ok(json!({})),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            Err(request.refuse(NOT_FOUND, error.message(), Some(json!({ "kind": "subscription" }))))
        }
        Err(error) => Err(refuse(request, &error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_lifetime_is_not_the_same_as_none() {
        let of = |more: Value| {
            let mut asked = json!({ "name": "x", "delivery": { "url": "https://a.dev" } });
            asked.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            serde_json::from_value::<Asked>(asked).ok().map(|asked| asked.lifetime)
        };
        assert_eq!(of(json!({})), Some(Lifetime::Usual));
        assert_eq!(of(json!({ "ttlMs": null })), Some(Lifetime::Forever));
        assert_eq!(of(json!({ "ttlMs": 5 })), Some(Lifetime::Ms(5)));
        assert_eq!(of(json!({ "ttlMs": 0 })), None);
    }
}
